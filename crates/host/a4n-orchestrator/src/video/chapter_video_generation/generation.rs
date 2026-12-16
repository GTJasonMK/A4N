impl OrchestratorContext {
    pub async fn preview_chapter_video_request_validated(
        &self,
        host_port: &dyn ChapterVideoPreviewHostPort,
        input: GenerateChapterVideoInput,
        prompt_override: Option<PreviewChapterVideoPromptOverrideInput>,
    ) -> Result<ChapterVideoRequestPreview, AppError> {
        let prepared = self
            .prepare_chapter_video_generation(
                host_port,
                input,
                VideoProviderValidationMode::Preview,
                prompt_override,
            )
            .await?;
        let body = host_port
            .chapter_video_provider_request_body_for_preview(VideoProviderRequestInput {
                user_id: prepared.user_id,
                project_id: prepared.project_id,
                config: prepared.context.config.clone(),
                request: prepared.context.request.clone(),
                provider_idempotency_key_sha256: None,
            })
            .await?;
        let descriptor = chapter_video_provider_descriptor(&prepared.context, &body.source_label)
            .map_err(AppError::InvalidArgument)?;
        Ok(ChapterVideoRequestPreview {
            request: body.request,
            request_kind: descriptor.request_kind,
            request_title: descriptor.request_title,
            note: descriptor.note,
        })
    }

    pub async fn run_chapter_video_generation_validated(
        &self,
        host_port: &dyn ChapterVideoGenerationHostPort,
        input: GenerateChapterVideoInput,
        progress: &mut VideoGenerationProgress<'_>,
    ) -> Result<GeneratedVideoRecord, AppError> {
        progress.progress(
            0,
            VIDEO_GENERATION_PROGRESS_TOTAL,
            "正在检查视频提示词和配置",
        )?;
        progress.check_cancelled("视频生成已停止")?;
        let prepared = self
            .prepare_chapter_video_generation(
                host_port,
                input,
                VideoProviderValidationMode::Generate,
                None,
            )
            .await?;
        let context = &prepared.context;
        self.ensure_video_capacity(&context.config).await?;

        progress.progress(2, VIDEO_GENERATION_PROGRESS_TOTAL, "正在创建视频生成记录")?;
        progress.check_cancelled("视频生成已停止")?;
        let video = self
            .create_chapter_video_generation_record(host_port, &prepared)
            .await?;
        if let Err(error) = self
            .ensure_created_video_capacity(&context.config, video.id)
            .await
        {
            return self
                .mark_generated_video_failed_validated(
                    video.id,
                    Some(context.prompt.id),
                    &error.to_string(),
                )
                .await;
        }

        progress.progress(3, VIDEO_GENERATION_PROGRESS_TOTAL, "正在调用视频模型")?;
        if progress.check_cancelled("视频生成已停止").is_err() {
            self.mark_generated_video_cancelled_validated(
                video.id,
                Some(context.prompt.id),
                "视频生成已停止",
            )
            .await?;
            return Err(AppError::Cancelled);
        }
        let prompt_length_context = video_request_prompt_length_context(&context.request);
        let mut provider_input = VideoProviderRequestInput {
            user_id: prepared.user_id,
            project_id: prepared.project_id,
            config: context.config.clone(),
            request: context.request.clone(),
            provider_idempotency_key_sha256: None,
        };
        provider_input.provider_idempotency_key_sha256 = progress
            .checkpoint_provider_request(
                video.id,
                &provider_input.config,
                &provider_input.request,
                &prepared.staging_artifacts,
            )
            .await?;
        let result = host_port
            .submit_chapter_video(provider_input, progress)
            .await
            .map_err(|error| {
                append_video_request_prompt_length_context(
                    error.to_string(),
                    &prompt_length_context,
                )
            });
        if let Ok(result) = &result
            && let Some(job_id) = result
                .provider_job_id
                .as_deref()
                .filter(|id| !id.trim().is_empty())
        {
            progress
                .checkpoint_provider_job(video.id, &context.config, job_id)
                .await?;
        }
        if result.as_ref().is_ok_and(|result| result.bytes.is_empty()) {
            progress.progress(
                4,
                VIDEO_GENERATION_PROGRESS_TOTAL,
                "视频模型已提交异步任务，开始等待生成结果",
            )?;
        } else {
            progress.progress(
                6,
                VIDEO_GENERATION_PROGRESS_TOTAL,
                "视频模型已返回，正在保存文件",
            )?;
        }
        let updated = self
            .apply_video_provider_result_validated(
                VideoProviderExecutionInput {
                    video,
                    config: context.config.clone(),
                    prompt_id: Some(context.prompt.id),
                    missing_result_message: "视频 provider 未返回文件或任务 ID".to_string(),
                    cancel_token: progress.cancel_token(),
                },
                result,
                host_port.video_provider_host_port(),
            )
            .await?;
        progress.progress(7, VIDEO_GENERATION_PROGRESS_TOTAL, "视频文件已保存")?;
        Ok(updated)
    }

    async fn prepare_chapter_video_generation(
        &self,
        host_port: &dyn ChapterVideoPreviewHostPort,
        input: GenerateChapterVideoInput,
        mode: VideoProviderValidationMode,
        mut prompt_override: Option<PreviewChapterVideoPromptOverrideInput>,
    ) -> Result<PreparedChapterVideoGeneration, AppError> {
        let GenerateChapterVideoInput {
            user_id,
            project_id,
            chapter_id,
            prompt_id,
            config_id,
        } = input;
        let preview_reference_images = prompt_override
            .as_mut()
            .and_then(|input| input.reference_image_ids_json.take())
            .map(|ids| PreviewReferenceImages { ids });
        let PreparedChapterVideo {
            mut prompt,
            provider_workflow,
            source_prompt_type,
            video_execution_identity,
            boundary_frame_ids,
            storyboard_image_id,
            provider_reference_image_ids,
            provider_reference_image_ids_json,
            prompt_reference_image_count,
        } = self
            .video_preparation
            .prepare_chapter_video(
                user_id,
                PrepareChapterVideoInput {
                    project_id,
                    chapter_id,
                    prompt_id,
                    mode,
                    preview_reference_images,
                },
            )
            .await?;
        let mut provider_input_note = None;
        if mode == VideoProviderValidationMode::Preview {
            apply_chapter_video_prompt_preview_override(
                &mut prompt,
                prompt_override,
                &mut provider_input_note,
            )
            .map_err(AppError::InvalidArgument)?;
        }

        let config = host_port
            .resolve_video_config_for_preview(config_id)
            .await?;
        validate_video_duration_for_provider_config_secs(&config, prompt.duration_secs)
            .map_err(AppError::InvalidArgument)?;

        let prompt_reference_image_ids_json = prompt.reference_image_ids_json.clone();
        let prompt_workflow_mode = prompt.workflow_mode.clone();
        let storyboard_workflow = provider_workflow.uses_storyboard();
        enforce_provider_image_binding_contract(
            &config.backend,
            provider_workflow,
            prompt_reference_image_count,
        )
        .map_err(AppError::InvalidArgument)?;

        let transport = host_port.resolve_image_transport_for_preview(&config.backend)?;
        if transport == ProviderImageInputTransport::RemoteTempUpload {
            append_provider_input_note(
                &mut provider_input_note,
                "远端临时媒体上传：生成时会携带用户、项目和来源图片归属上传，并要求远端返回最长 24 小时有效的 HTTPS artifact；预览省略真实图片数据。",
            );
        }
        let provider_reference_image_count = provider_reference_image_ids.len();
        if storyboard_workflow && storyboard_image_id.is_some() {
            append_provider_input_note(
                &mut provider_input_note,
                format!(
                    "分镜模式已将分镜图作为第 1 张 reference_images 发送，后续为素材参考图；实际参考图 ID 顺序：{}",
                    joined_ids(&provider_reference_image_ids)
                ),
            );
        }
        let selected_reference_image_ids = if config.backend != NEWAPI_VIDEO_BACKEND {
            provider_reference_image_ids
        } else {
            Vec::new()
        };
        let selected_first_frame_image_id = if storyboard_workflow
            || provider_workflow.uses_keyframes()
            || provider_workflow.uses_text_only()
        {
            None
        } else {
            boundary_frame_ids.first
        };
        let selected_last_frame_image_id = if matches!(
            provider_workflow,
            ProviderGenerationWorkflow::BoundaryFrames
        ) {
            boundary_frame_ids.last
        } else {
            None
        };
        let image_inputs = host_port
            .resolve_chapter_video_image_inputs_for_preview(ChapterVideoImageInput {
                user_id,
                project_id,
                chapter_id: Some(chapter_id),
                mode,
                transport,
                reference_image_ids: selected_reference_image_ids,
                first_frame_image_id: selected_first_frame_image_id,
                last_frame_image_id: selected_last_frame_image_id,
            })
            .await?;
        if config.backend == NEWAPI_VIDEO_BACKEND && mode == VideoProviderValidationMode::Generate {
            ensure_newapi_first_frame_image_supported(image_inputs.first_frame_image_url.as_ref())
                .map_err(AppError::InvalidArgument)?;
        }
        let first_frame_image_url_available = image_inputs.first_frame_image_url.is_some();
        let last_frame_image_url_available = image_inputs.last_frame_image_url.is_some();
        let image_binding = ProviderPromptImageBinding {
            has_first_frame_image: first_frame_image_url_available,
            has_last_frame_image: last_frame_image_url_available,
            reference_image_count: image_inputs.reference_image_urls.len(),
            has_storyboard_reference_image: storyboard_workflow && storyboard_image_id.is_some(),
        };
        let full_prompt = build_video_generation_provider_prompt_with_renderer(
            self,
            &prompt,
            provider_workflow,
            image_binding,
        )
        .await
        .map_err(AppError::InvalidArgument)?;
        let prompt_source = prompt
            .metadata_json
            .as_ref()
            .and_then(|metadata| metadata.get("source"))
            .cloned();
        let request = VideoGenerationRequest {
            prompt: full_prompt,
            negative_prompt: provider_specific_negative_prompt(prompt.negative_prompt.as_deref()),
            width: config.default_width,
            height: config.default_height,
            duration_secs: prompt.duration_secs,
            fps: config.default_fps,
            model: config.model.clone(),
            media: a4n_video::VideoMediaInput::from_images(
                image_inputs.first_frame_image_url,
                image_inputs.last_frame_image_url,
                image_inputs.reference_image_urls,
            )
            .map_err(AppError::InvalidArgument)?,
        };
        enforce_provider_prompt_length_contract(
            &config.backend,
            &request.prompt,
            request.negative_prompt.as_deref(),
        )
        .map_err(AppError::InvalidArgument)?;
        Ok(PreparedChapterVideoGeneration {
            user_id,
            project_id,
            chapter_id,
            staging_artifacts: image_inputs.staging_artifacts,
            context: ChapterVideoProviderRequestContext {
                prompt,
                config,
                request,
                prompt_reference_image_ids: prompt_reference_image_ids_json,
                provider_reference_image_ids: provider_reference_image_ids_json,
                prompt_source,
                workflow_mode: prompt_workflow_mode,
                source_prompt_type: Some(source_prompt_type),
                video_execution_identity,
                boundary_frame_ids,
                prompt_reference_image_count,
                provider_reference_image_count,
                first_frame_image_url_available,
                last_frame_image_url_available,
                provider_input_note,
            },
        })
    }

    async fn create_chapter_video_generation_record(
        &self,
        host_port: &dyn ChapterVideoGenerationHostPort,
        prepared: &PreparedChapterVideoGeneration,
    ) -> Result<GeneratedVideoRecord, AppError> {
        let context = &prepared.context;
        let snapshot_request = sanitized_chapter_video_request_for_snapshot(context)
            .map_err(AppError::InvalidArgument)?;
        let body = host_port
            .chapter_video_provider_request_body(VideoProviderRequestInput {
                user_id: prepared.user_id,
                project_id: prepared.project_id,
                config: context.config.clone(),
                request: snapshot_request,
                provider_idempotency_key_sha256: None,
            })
            .await?;
        let descriptor =
            chapter_video_provider_descriptor(context, &format!("生成时{}", body.source_label))
                .map_err(AppError::InvalidArgument)?;
        let provider_request_snapshot = provider_request_snapshot_value(
            "chapter_video",
            descriptor.request_title,
            descriptor.request_kind,
            Some("chapter_video_prompt"),
            Some(descriptor.note),
            body.request,
        );
        let mut metadata = json!({
            "config_id": context.config.id,
            "prompt_id": context.prompt.id,
            "shot_number": context.prompt.shot_number,
            "source": context.prompt_source.clone(),
            "source_prompt_type": context.source_prompt_type.clone(),
            "video_execution_identity": context.video_execution_identity.clone(),
            "prompt_output_language": context.prompt.metadata_json.as_ref()
                .and_then(|metadata| metadata.get("prompt_output_language")),
            "prompt_reference_image_ids": context.prompt_reference_image_ids.clone(),
            "prompt_reference_image_count": context.prompt_reference_image_count,
            "provider_reference_image_ids": context.provider_reference_image_ids.clone(),
            "provider_reference_image_count": context.provider_reference_image_count,
            "start_frame_image_id": context.boundary_frame_ids.first,
            "boundary_frame_image_ids": {
                "first": context.boundary_frame_ids.first,
                "last": context.boundary_frame_ids.last
            },
            "boundary_frame_image_count": usize::from(context.boundary_frame_ids.first.is_some())
                + usize::from(context.boundary_frame_ids.last.is_some()),
            "boundary_frame_image_url_count": usize::from(context.first_frame_image_url_available)
                + usize::from(context.last_frame_image_url_available),
            "boundary_frame_request": {
                "first_frame_image_url": context.first_frame_image_url_available,
                "last_frame_image_url": context.last_frame_image_url_available,
            },
            "provider_request_snapshot": provider_request_snapshot.clone(),
            "runtime_config_snapshot": host_port.runtime_config_snapshot(),
        });
        if context.prompt.timeline_item_id.is_none()
            && let Some(fingerprint) = context
                .video_execution_identity
                .get("generation_asset_fingerprint")
                .cloned()
        {
            metadata["generation_asset_fingerprint"] = fingerprint;
        }
        self.create_video_generation_record_validated(VideoGenerationRecordInput {
            project_id: prepared.project_id,
            chapter_id: Some(prepared.chapter_id),
            video_type: a4n_domain::video_workflow::VIDEO_TYPE_CHAPTER.into(),
            workflow_mode: Some(context.workflow_mode.clone()),
            prompt: context.request.prompt.clone(),
            negative_prompt: context.request.negative_prompt.clone(),
            model: context.config.model.clone(),
            width: context.request.width,
            height: context.request.height,
            duration_secs: context.request.duration_secs as f32,
            fps: context.request.fps,
            source_video_id: None,
            source_image_id: context.boundary_frame_ids.first,
            metadata_json: Some(metadata),
            provider_request_snapshot,
            provider_backend: context.config.backend.clone(),
            step_key: "generate_chapter_video".to_string(),
            title: "章节视频 provider 生成".to_string(),
            prompt_template_name: Some("chapter_video_prompt".to_string()),
            prompt_id: Some(context.prompt.id),
        })
        .await
    }
}

fn joined_ids(ids: &[i64]) -> String {
    ids.iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}
