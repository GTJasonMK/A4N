impl OrchestratorContext {
    pub async fn prepare_scene_image_request_validated(
        &self,
        host: &dyn ImageGenerationHostPort,
        user_id: i64,
        input: GenerateSceneImageInput,
    ) -> Result<PreparedImageGenerationRequest, AppError> {
        self.require_image_project_editor(user_id, input.project_id)
            .await?;
        self.prepare_direct_image(
            host,
            scene_image_plan(input),
            ImageChapterBindingAccess::ReadOnly,
        )
        .await
        .map(|prepared| prepared.preview)
    }

    pub async fn generate_scene_image_validated(
        &self,
        host: &dyn ImageGenerationHostPort,
        user_id: i64,
        input: GenerateSceneImageInput,
        progress: &ImageGenerationProgress<'_>,
    ) -> Result<GeneratedImageSummary, AppError> {
        self.require_image_project_editor(user_id, input.project_id)
            .await?;
        self.generate_direct_image(host, user_id, scene_image_plan(input), progress)
            .await
    }

    pub async fn prepare_canvas_image_request_validated(
        &self,
        host: &dyn ImageGenerationHostPort,
        user_id: i64,
        input: GenerateCanvasImageInput,
    ) -> Result<PreparedImageGenerationRequest, AppError> {
        self.require_image_project_editor(user_id, input.project_id)
            .await?;
        self.prepare_direct_image(
            host,
            canvas_image_plan(input),
            ImageChapterBindingAccess::ReadOnly,
        )
        .await
        .map(|prepared| prepared.preview)
    }

    pub async fn generate_galgame_image_validated(
        &self,
        host: &dyn ImageGenerationHostPort,
        user_id: i64,
        input: GenerateGalgameImageInput,
        progress: &ImageGenerationProgress<'_>,
    ) -> Result<GeneratedImageSummary, AppError> {
        if input.generation_spec_id <= 0 || input.target_entity_id <= 0 {
            return Err(AppError::InvalidArgument(
                "generation_spec_id 和 target_entity_id 必须是正整数".to_string(),
            ));
        }
        self.require_image_project_editor(user_id, input.project_id)
            .await?;
        if !a4n_db::project::project_source_snapshot_allowed(
            self.database.executor(),
            input.project_id,
            input.source_snapshot_id,
        )
        .await?
        {
            return Err(AppError::InvalidArgument(
                "Galgame 图片源快照不属于项目实际使用的来源".into(),
            ));
        }
        self.generate_direct_image(host, user_id, galgame_image_plan(input), progress)
            .await
    }

    pub async fn generate_object_profile_image_prompt_validated(
        &self,
        user_id: i64,
        input: &ObjectProfileImageInput,
    ) -> Result<ObjectProfileImagePromptOutput, AppError> {
        let material = self.object_profile_image_material(user_id, input).await?;
        Ok(ObjectProfileImagePromptOutput {
            object_profile_id: material.profile_id,
            object_name: material.name,
            prompt: material.prompt,
        })
    }

    pub async fn generate_scene_profile_image_prompt_validated(
        &self,
        user_id: i64,
        input: &SceneProfileImageInput,
    ) -> Result<SceneProfileImagePromptOutput, AppError> {
        let material = self.scene_profile_image_material(user_id, input).await?;
        Ok(SceneProfileImagePromptOutput {
            scene_profile_id: material.profile_id,
            scene_name: material.name,
            prompt: material.prompt,
        })
    }

    pub async fn prepare_object_profile_image_request_validated(
        &self,
        host: &dyn ImageGenerationHostPort,
        user_id: i64,
        input: ObjectProfileImageInput,
    ) -> Result<PreparedImageGenerationRequest, AppError> {
        let config_id = input.config_id;
        let chapter_id = input.chapter_id;
        let (width, height) = required_image_size(input.width, input.height)?;
        let material = self.object_profile_image_material(user_id, &input).await?;
        self.prepare_profile_image_request(host, material, config_id, chapter_id, width, height)
            .await
    }

    pub async fn generate_object_profile_image_validated(
        &self,
        host: &dyn ImageGenerationHostPort,
        user_id: i64,
        input: ObjectProfileImageInput,
        progress: &ImageGenerationProgress<'_>,
    ) -> Result<GeneratedImageSummary, AppError> {
        let config_id = input.config_id;
        let chapter_id = input.chapter_id;
        let (width, height) = required_image_size(input.width, input.height)?;
        let material = self.object_profile_image_material(user_id, &input).await?;
        self.generate_profile_image(
            host, user_id, material, config_id, chapter_id, width, height, progress,
        )
        .await
    }

    pub async fn generate_scene_profile_image_validated(
        &self,
        host: &dyn ImageGenerationHostPort,
        user_id: i64,
        input: SceneProfileImageInput,
        progress: &ImageGenerationProgress<'_>,
    ) -> Result<GeneratedImageSummary, AppError> {
        let config_id = input.config_id;
        let chapter_id = input.chapter_id;
        let (width, height) = required_image_size(input.width, input.height)?;
        let material = self.scene_profile_image_material(user_id, &input).await?;
        self.generate_profile_image(
            host, user_id, material, config_id, chapter_id, width, height, progress,
        )
        .await
    }

    pub async fn prepare_page_image_request_validated(
        &self,
        host: &dyn ImageGenerationHostPort,
        input: GeneratePageImageInput,
        plan: MangaPageImagePlan,
    ) -> Result<PreparedImageGenerationRequest, AppError> {
        Self::prepare_page_image(host, &input, plan)
            .await
            .map(|prepared| prepared.preview)
    }

    pub(crate) async fn generate_page_image_attached_validated(
        &self,
        host: &dyn ImageGenerationHostPort,
        user_id: i64,
        job: MangaPageImageJob,
        workflow_run_id: i64,
        progress: &ImageGenerationProgress<'_>,
    ) -> Result<GeneratedImageSummary, AppError> {
        if workflow_run_id <= 0 {
            return Err(AppError::InvalidArgument(
                "workflow_run_id 必须大于 0".to_string(),
            ));
        }
        self.generate_page_image_with_workflow_validated(
            host,
            user_id,
            job,
            ImageGenerationWorkflowBinding::Attached { workflow_run_id },
            progress,
            None,
        )
        .await
    }

    pub(super) async fn generate_page_image_with_workflow_validated(
        &self,
        host: &dyn ImageGenerationHostPort,
        user_id: i64,
        job: MangaPageImageJob,
        workflow: ImageGenerationWorkflowBinding,
        progress: &ImageGenerationProgress<'_>,
        records: Option<&dyn MangaRecordApplicationPort>,
    ) -> Result<GeneratedImageSummary, AppError> {
        progress.progress(0, 4, "正在读取整页漫画提示词");
        check_progress_cancelled(progress)?;
        let MangaPageImageJob {
            input,
            plan,
            resume_from_checkpoint,
            bound_image_id,
        } = job;
        let GeneratePageImageInput {
            chapter_number,
            page_number,
            project_id,
            ..
        } = input;
        let MangaPageImagePlan {
            chapter_id,
            page_prompt_id,
            prompt_updated_at,
            ..
        } = plan;
        let prepared = Self::prepare_page_image(host, &input, plan).await?;
        let mut execution = ImageGenerationExecutionInput {
            requested_by_user_id: user_id,
            project_id,
            chapter_id: Some(chapter_id),
            image_type: "manga_page".into(),
            command: "image_page".into(),
            file_extra: Some(format!("ch{chapter_number:02}_pg{page_number:02}")),
            file_context: "漫画页图片".into(),
            width: prepared.preview.request.width,
            height: prepared.preview.request.height,
            config: prepared.preview.config,
            request: prepared.preview.request,
            panel_id: Some(prepared.panel_id),
            metadata_json: Some(prepared.metadata_json),
            runtime_config_snapshot: host.runtime_config_snapshot(),
            workflow,
        };
        if let ImageGenerationWorkflowBinding::Attached { workflow_run_id } = execution.workflow {
            let request =
                super::image_generation_request_trace_json(&execution.config, &execution.request);
            let fingerprint_json = crate::media::image_generation_workflow_fingerprint(
                project_id,
                Some(chapter_id),
                &execution.command,
                &execution.image_type,
                execution.panel_id.as_deref(),
                &request,
                execution.metadata_json.as_ref(),
            );
            let step_key = crate::media::image_generation_step_key(&execution.command);
            if let Some(image_id) = bound_image_id {
                let summary = self
                    .restore_bound_manga_page_image(
                        host,
                        &execution,
                        workflow_run_id,
                        &step_key,
                        image_id,
                        fingerprint_json,
                    )
                    .await?;
                progress.progress(4, 4, "整页漫画已从已保存图片恢复");
                return Ok(summary);
            }
            execution.workflow = self
                .manga_page_image_workflow_item(
                    workflow_run_id,
                    step_key,
                    page_number,
                    fingerprint_json,
                    resume_from_checkpoint,
                )
                .await?;
        }
        let publish = records.map(|records| -> PublishImage<'_> {
            Box::new(move |image_id| {
                Box::pin(records.publish_page_image(
                    user_id,
                    PublishMangaPageImageInput {
                        project_id,
                        chapter_id,
                        page_number,
                        page_prompt_id,
                        image_id,
                        expected_prompt_updated_at: prompt_updated_at,
                    },
                ))
            })
        });
        progress.progress(1, 4, "正在调用图片模型");
        let outcome = self
            .run_image_generation_with_publication(host, execution, progress, publish)
            .await?;
        progress.progress(
            4,
            4,
            if outcome.restored {
                "整页漫画已从断点恢复"
            } else {
                "整页漫画已生成"
            },
        );
        Ok(outcome.summary)
    }

    async fn restore_bound_manga_page_image(
        &self,
        host: &dyn ImageGenerationHostPort,
        input: &ImageGenerationExecutionInput,
        workflow_run_id: i64,
        legacy_step: &str,
        image_id: i64,
        mut fingerprint: Value,
    ) -> Result<GeneratedImageSummary, AppError> {
        self.require_image_project_editor(input.requested_by_user_id, input.project_id)
            .await?;
        let _guard = self.lock_image_publications().await;
        let mismatch = || AppError::InvalidState {
            current: format!("图片 #{image_id} 的发布记录与此次漫画成图请求不一致"),
            operation: "恢复已绑定的漫画图片".into(),
        };
        let publication =
            a4n_db::video::image_publication_record_by_image_id(self.database.executor(), image_id)
                .await
                .map_err(crate::video::video_db_error)?
                .filter(|record| {
                    record.project_id == input.project_id
                        && record.status == a4n_domain::media::IMAGE_PUBLICATION_STATUS_PUBLISHED
                })
                .ok_or_else(mismatch)?;
        let saved_version = publication
            .metadata_json
            .as_ref()
            .and_then(|metadata| metadata["page_prompt_updated_at"].as_str())
            .ok_or_else(mismatch)?;
        // Older workflows shared one checkpoint across pages. Each publication keeps its own request identity.
        fingerprint["metadata"]["page_prompt_updated_at"] = Value::String(saved_version.to_owned());
        if publication.publication_id
            != image_generation_publication_id(workflow_run_id, legacy_step, &fingerprint)?
        {
            return Err(mismatch());
        }
        let image = self
            .restore_published_image(host, input, &publication)
            .await?;
        if image.id != image_id {
            return Err(mismatch());
        }
        Ok(super::generated_image_record_summary(&image))
    }

    async fn manga_page_image_workflow_item(
        &self,
        workflow_run_id: i64,
        legacy_step: String,
        page_number: i32,
        mut fingerprint_json: Value,
        resume_from_checkpoint: bool,
    ) -> Result<ImageGenerationWorkflowBinding, AppError> {
        // Pipeline status writes advance this version even when the model input is unchanged.
        if let Some(metadata) = fingerprint_json["metadata"].as_object_mut() {
            metadata.remove("page_prompt_updated_at");
        }
        if resume_from_checkpoint
            && let Some(checkpoint) = a4n_db::workflow::workflow_checkpoint_summary_by_step_in(
                self.database.executor(),
                workflow_run_id,
                &legacy_step,
            )
            .await?
            && checkpoint.status == a4n_domain::workflow::WORKFLOW_STATUS_COMPLETED
            && let Some(mut previous) = checkpoint.input_fingerprint_json
        {
            let original = previous.clone();
            if let Some(metadata) = previous["metadata"].as_object_mut() {
                metadata.remove("page_prompt_updated_at");
            }
            if previous == fingerprint_json {
                return Ok(ImageGenerationWorkflowBinding::ExistingItem {
                    workflow_run_id,
                    step_key: legacy_step,
                    step_order: checkpoint.step_order,
                    fingerprint_json: original,
                });
            }
        }
        Ok(ImageGenerationWorkflowBinding::ExistingItem {
            workflow_run_id,
            step_key: format!("{legacy_step}.page.{page_number}"),
            step_order: page_number,
            fingerprint_json,
        })
    }

    pub async fn prepare_batch_images_request_validated(
        &self,
        host: &dyn ImageGenerationHostPort,
        user_id: i64,
        input: GenerateBatchImagesInput,
    ) -> Result<Vec<PreparedImageGenerationRequest>, AppError> {
        self.require_image_project_editor(user_id, input.project_id)
            .await?;
        let jobs = self
            .build_batch_image_jobs(host, user_id, input.project_id, &input.requests, false)
            .await?;
        Ok(jobs
            .into_iter()
            .map(|job| PreparedImageGenerationRequest {
                project_id: input.project_id,
                image_type: job.execution.image_type,
                prompt_name: None,
                subject_name: None,
                preview_notes: job.preview_notes,
                config: job.execution.config,
                request: job.execution.request,
            })
            .collect())
    }

    pub async fn generate_batch_images_validated(
        &self,
        host: &dyn ImageGenerationHostPort,
        user_id: i64,
        input: GenerateBatchImagesInput,
        progress: &ImageGenerationProgress<'_>,
    ) -> Result<super::super::super::BatchImageGenerationOutcome, AppError> {
        self.require_image_project_editor(user_id, input.project_id)
            .await?;
        if input.requests.is_empty() {
            return Err(AppError::InvalidArgument(
                "批量图片请求不能为空".to_string(),
            ));
        }
        let total = u32::try_from(input.requests.len()).map_err(|_| {
            AppError::InvalidArgument(format!(
                "图片生成请求数量超过 u32 上限：{}",
                input.requests.len()
            ))
        })?;
        progress.progress(0, total.max(1), "正在准备批量图片请求");
        let items = self
            .build_batch_image_jobs(host, user_id, input.project_id, &input.requests, true)
            .await?
            .into_iter()
            .map(|job| job.execution)
            .collect();
        self.run_batch_image_generation_validated(
            host,
            BatchImageGenerationApplicationInput {
                requested_by_user_id: user_id,
                project_id: input.project_id,
                requests: input.requests,
                items,
                runtime_config_snapshot: host.runtime_config_snapshot(),
            },
            progress,
        )
        .await
    }

    async fn prepare_profile_image_request(
        &self,
        host: &dyn ImageGenerationHostPort,
        material: ProfileImageMaterial,
        config_id: Option<i64>,
        chapter_id: Option<i64>,
        width: i32,
        height: i32,
    ) -> Result<PreparedImageGenerationRequest, AppError> {
        let subject_name = material.name.clone();
        let prepared = self
            .prepare_direct_image(
                host,
                profile_image_plan(material, config_id, chapter_id, width, height),
                ImageChapterBindingAccess::ReadOnly,
            )
            .await?;
        Ok(PreparedImageGenerationRequest {
            subject_name: Some(subject_name),
            ..prepared.preview
        })
    }

    async fn generate_profile_image(
        &self,
        host: &dyn ImageGenerationHostPort,
        user_id: i64,
        material: ProfileImageMaterial,
        config_id: Option<i64>,
        chapter_id: Option<i64>,
        width: i32,
        height: i32,
        progress: &ImageGenerationProgress<'_>,
    ) -> Result<GeneratedImageSummary, AppError> {
        self.generate_direct_image(
            host,
            user_id,
            profile_image_plan(material, config_id, chapter_id, width, height),
            progress,
        )
        .await
    }

    async fn generate_direct_image(
        &self,
        host: &dyn ImageGenerationHostPort,
        user_id: i64,
        plan: DirectImagePlan,
        progress: &ImageGenerationProgress<'_>,
    ) -> Result<GeneratedImageSummary, AppError> {
        progress.progress(0, 3, "正在准备图片生成配置");
        check_progress_cancelled(progress)?;
        let prepared = self
            .prepare_direct_image(host, plan, ImageChapterBindingAccess::Writable)
            .await?;
        progress.progress(1, 3, "正在调用图片模型");
        let outcome = self
            .execute_prepared_direct_image(host, user_id, prepared, progress)
            .await?;
        progress.progress(
            3,
            3,
            if outcome.restored {
                "图片已从断点恢复"
            } else {
                "图片已保存"
            },
        );
        Ok(outcome.summary)
    }

    async fn prepare_direct_image(
        &self,
        host: &dyn ImageGenerationHostPort,
        mut plan: DirectImagePlan,
        access: ImageChapterBindingAccess,
    ) -> Result<PreparedDirectImage, AppError> {
        plan.image_type = required_text(&plan.image_type, "image_type")?.to_string();
        plan.prompt = required_text(&plan.prompt, "prompt")?.to_string();
        let (chapter_id, source_metadata) = self
            .resolve_image_chapter_binding(
                plan.project_id,
                plan.chapter_id,
                plan.source_snapshot_id,
                access,
            )
            .await?;
        let config = host.resolve_image_config(plan.config_id).await?;
        let supported_sizes = image_sizes_from_json(&config.supported_sizes_json)?;
        ensure_image_size_supported(&supported_sizes, plan.width, plan.height)?;
        let base_metadata = Some(json!({
            "config_id": config.id,
            "backend": config.backend,
            "image_type": plan.image_type,
        }));
        let metadata_json = merge_direct_image_metadata(base_metadata, plan.metadata_json.clone());
        let metadata_json = merge_source_metadata(metadata_json, source_metadata, true);
        let request = ImageGenerationRequest {
            prompt: plan.prompt.clone(),
            width: plan.width,
            height: plan.height,
            model: config.model.clone(),
            reference_images: Vec::new(),
        };
        Ok(PreparedDirectImage {
            preview: PreparedImageGenerationRequest {
                project_id: plan.project_id,
                image_type: plan.image_type.clone(),
                prompt_name: None,
                subject_name: None,
                preview_notes: Vec::new(),
                config,
                request,
            },
            plan,
            chapter_id,
            metadata_json,
        })
    }

    async fn execute_prepared_direct_image(
        &self,
        host: &dyn ImageGenerationHostPort,
        user_id: i64,
        prepared: PreparedDirectImage,
        progress: &ImageGenerationProgress<'_>,
    ) -> Result<super::ImageGenerationExecutionOutcome, AppError> {
        self.run_image_generation_validated(
            host,
            ImageGenerationExecutionInput {
                requested_by_user_id: user_id,
                project_id: prepared.plan.project_id,
                chapter_id: prepared.chapter_id,
                image_type: prepared.plan.image_type,
                command: prepared.plan.command,
                file_extra: prepared.plan.file_extra,
                file_context: prepared.plan.file_context,
                width: prepared.preview.request.width,
                height: prepared.preview.request.height,
                config: prepared.preview.config,
                request: prepared.preview.request,
                panel_id: prepared.plan.panel_id,
                metadata_json: prepared.metadata_json,
                runtime_config_snapshot: host.runtime_config_snapshot(),
                workflow: prepared.plan.workflow,
            },
            progress,
        )
        .await
    }

    async fn prepare_page_image(
        host: &dyn ImageGenerationHostPort,
        input: &GeneratePageImageInput,
        plan: MangaPageImagePlan,
    ) -> Result<PreparedPageImage, AppError> {
        let panel_id = format!("page{}", input.page_number);
        let reference_images = collect_bound_reference_images(
            host,
            &plan.system_reference_images,
            &plan.reference_bindings,
        )?;
        let reference_image_count = reference_images.len();
        let config = host.resolve_image_config(None).await?;
        let supported_sizes = image_sizes_from_json(&config.supported_sizes_json)?;
        ensure_image_size_supported(&supported_sizes, input.width, input.height)?;
        let reference_image_mode = if reference_images.is_empty() {
            "none".to_string()
        } else if a4n_domain::image::image_backend_supports_reference_images(&config.backend) {
            "image_input".to_string()
        } else {
            return Err(AppError::InvalidArgument(format!(
                "当前图片后端 {} 不支持真实参考图输入，请切换到 openai-compatible-image-edit、openai-chat-image 或 cliproxy-image，或解除本页参考图绑定",
                config.backend
            )));
        };
        let request = ImageGenerationRequest {
            prompt: plan.prompt,
            width: input.width,
            height: input.height,
            model: config.model.clone(),
            reference_images,
        };
        let metadata_json = json!({
            "config_id": config.id,
            "backend": config.backend,
            "chapter_number": input.chapter_number,
            "page_number": input.page_number,
            "panel_id": panel_id,
            "prompt_type": MANGA_PAGE_PROMPT_TYPE,
            "page_prompt_id": plan.page_prompt_id,
            "page_prompt_updated_at": plan.prompt_updated_at.to_string(),
            "generation_mode": "direct_page",
            "reference_bindings": plan.reference_bindings,
            "system_reference_images": plan.system_reference_images,
            "reference_image_count": reference_image_count,
            "reference_image_mode": reference_image_mode,
            "source": plan.source,
        });
        Ok(PreparedPageImage {
            preview: PreparedImageGenerationRequest {
                project_id: input.project_id,
                image_type: "manga_page".to_string(),
                prompt_name: Some(MANGA_PAGE_PROMPT_TYPE.to_string()),
                subject_name: None,
                preview_notes: vec![format!(
                    "参考图数量：{reference_image_count}；参考图模式：{reference_image_mode}"
                )],
                config,
                request,
            },
            panel_id,
            metadata_json,
        })
    }

    async fn object_profile_image_material(
        &self,
        user_id: i64,
        input: &ObjectProfileImageInput,
    ) -> Result<ProfileImageMaterial, AppError> {
        require_positive(input.object_profile_id, "object_profile_id")?;
        let profile = self
            .object_profile_record_by_id(input.object_profile_id)
            .await?;
        self.require_image_project_editor(user_id, profile.project_id)
            .await?;
        Ok(object_profile_material(profile, input))
    }

    async fn scene_profile_image_material(
        &self,
        user_id: i64,
        input: &SceneProfileImageInput,
    ) -> Result<ProfileImageMaterial, AppError> {
        require_positive(input.scene_profile_id, "scene_profile_id")?;
        let profile = self.scene_profile_by_id(input.scene_profile_id).await?;
        self.require_image_project_editor(user_id, profile.project_id)
            .await?;
        Ok(scene_profile_material(profile, input))
    }

    async fn require_image_project_editor(
        &self,
        user_id: i64,
        project_id: i64,
    ) -> Result<(), AppError> {
        require_positive(project_id, "project_id")?;
        self.verify_project_permission(project_id, user_id, ProjectAccessRole::Editor)
            .await
            .map(|_| ())
    }

    async fn resolve_image_chapter_binding(
        &self,
        project_id: i64,
        chapter_id: Option<i64>,
        source_snapshot_id: Option<i64>,
        access: ImageChapterBindingAccess,
    ) -> Result<(Option<i64>, Option<Value>), AppError> {
        require_positive(project_id, "project_id")?;
        let project = self
            .project_by_id(project_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("项目不存在: {project_id}")))?;
        self.resolve_image_chapter_binding_for_project(
            project_id,
            &project,
            chapter_id,
            source_snapshot_id,
            access,
        )
        .await
    }

    async fn resolve_image_chapter_binding_for_project(
        &self,
        project_id: i64,
        project: &ProjectRecord,
        chapter_id: Option<i64>,
        source_snapshot_id: Option<i64>,
        access: ImageChapterBindingAccess,
    ) -> Result<(Option<i64>, Option<Value>), AppError> {
        let Some(chapter_id) = chapter_id else {
            return Ok((None, None));
        };
        let source_mode = project
            .source_mode()
            .map_err(|error| AppError::InvalidArgument(format!("项目 {project_id}: {error}")))?;
        let source_content = match source_mode {
            ProjectSourceMode::Self_ | ProjectSourceMode::Standalone => {
                let chapter = self
                    .chapter_by_id(chapter_id)
                    .await?
                    .ok_or_else(|| AppError::NotFound(format!("章节 #{chapter_id} 不存在")))?;
                if chapter.project_id != project.id {
                    return Err(AppError::InvalidArgument(format!(
                        "章节 #{} 不属于项目 {project_id}",
                        chapter.id
                    )));
                }
                if chapter.status == "deleted" {
                    return Err(AppError::InvalidArgument(format!(
                        "第 {} 章已删除，不能绑定图片素材",
                        chapter.chapter_number
                    )));
                }
                if access == ImageChapterBindingAccess::Writable && chapter.status == "generating" {
                    return Err(AppError::InvalidArgument(format!(
                        "第 {} 章正在生成中，请等待完成后再绑定图片素材",
                        chapter.chapter_number
                    )));
                }
                chapter.content.clone()
            }
            ProjectSourceMode::Derived => {
                let root_project_id = project.root_project_id.ok_or_else(|| {
                    AppError::InvalidArgument(format!("派生项目缺少根文本项目: {project_id}"))
                })?;
                // Galgame supplies its target scene's snapshot; other image paths use the project source.
                let snapshot_id = source_snapshot_id
                    .or(project.source_snapshot_id)
                    .ok_or_else(|| {
                        AppError::InvalidArgument(format!("派生项目缺少源文本快照: {project_id}"))
                    })?;
                self.source_snapshot_chapter_content_by_snapshot_and_source(
                    root_project_id,
                    snapshot_id,
                    chapter_id,
                )
                .await?
                .ok_or_else(|| {
                    AppError::NotFound(format!(
                        "派生项目 {project_id} 的源快照不包含章节 {}",
                        chapter_id
                    ))
                })?
            }
            ProjectSourceMode::Freeform => {
                return Err(AppError::InvalidArgument(format!(
                    "图片链路不支持项目类型 {}: project_id={project_id}",
                    project.project_kind
                )));
            }
        };
        let source_metadata = if source_content.trim().is_empty() {
            None
        } else {
            Some(image_source_metadata(&source_content))
        };
        Ok((Some(chapter_id), source_metadata))
    }

    async fn build_batch_image_jobs(
        &self,
        host: &dyn ImageGenerationHostPort,
        user_id: i64,
        project_id: i64,
        requests: &[Value],
        enforce_generation_locks: bool,
    ) -> Result<Vec<PreparedBatchImageJob>, AppError> {
        let mut jobs = Vec::with_capacity(requests.len());
        let mut video_frame_requests = BTreeSet::<(String, i64)>::new();
        let mut project = None;
        for (index, item) in requests.iter().enumerate() {
            ensure_batch_image_item_shape(index, item).map_err(AppError::InvalidArgument)?;
            let prompt = item
                .get("prompt")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::InvalidArgument("每项必须含 prompt 字段".to_string()))?
                .trim();
            if prompt.is_empty() {
                return Err(AppError::InvalidArgument(format!(
                    "第 {} 项 prompt 不能为空",
                    index + 1
                )));
            }
            let image_type = item
                .get("image_type")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    AppError::InvalidArgument("每项必须含非空 image_type 字段".to_string())
                })?
                .to_string();
            let chapter_id =
                optional_json_i64_field(item, "chapter_id").map_err(AppError::InvalidArgument)?;
            let negative_prompt = optional_json_string_field(item, "negative_prompt")
                .map_err(AppError::InvalidArgument)?;
            let prompt = compose_batch_image_prompt(prompt, &image_type, negative_prompt);
            let panel_id = optional_json_string_field(item, "panel_id")
                .map_err(AppError::InvalidArgument)?
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(ToString::to_string);
            let metadata_json = item
                .get("metadata_json")
                .filter(|value| !value.is_null())
                .cloned();
            let config_id =
                optional_json_i64_field(item, "config_id").map_err(AppError::InvalidArgument)?;
            let mut reference_image_ids =
                batch_item_reference_image_ids(item).map_err(AppError::InvalidArgument)?;
            if project.is_none() {
                project = Some(
                    self.project_by_id(project_id)
                        .await?
                        .ok_or_else(|| AppError::NotFound(format!("项目不存在: {project_id}")))?,
                );
            }
            let (chapter_id, source_metadata) = self
                .resolve_image_chapter_binding_for_project(
                    project_id,
                    project.as_ref().expect("batch project is loaded"),
                    chapter_id,
                    None,
                    if enforce_generation_locks {
                        ImageChapterBindingAccess::Writable
                    } else {
                        ImageChapterBindingAccess::ReadOnly
                    },
                )
                .await?;
            let mut metadata_json = merge_source_metadata(metadata_json, source_metadata, false);
            let mut preview_notes = Vec::new();
            let video_frame_context = video_frame_image_generation_context(metadata_json.as_ref())
                .map_err(AppError::InvalidArgument)?
                .map(|context| {
                    (
                        context.source.to_string(),
                        context.generation_label,
                        context.prompt_id,
                    )
                });
            if let Some((source, generation_label, prompt_id)) = &video_frame_context {
                let key = (source.clone(), *prompt_id);
                if !video_frame_requests.insert(key) {
                    return Err(AppError::InvalidArgument(format!(
                        "批量成图包含重复的{}请求：视频帧提示词 #{}",
                        generation_label, prompt_id
                    )));
                }
                if !enforce_generation_locks {
                    preview_notes.push(format!(
                        "{}绑定视频帧提示词 #{}；预览按当前有效参考图构造图片 provider 请求。",
                        generation_label, prompt_id
                    ));
                }
                use a4n_video_host_contract::{
                    VideoProviderValidationMode, preparation::PrepareVideoFrameImageInput,
                };
                let chapter_id = chapter_id
                    .ok_or_else(|| AppError::InvalidArgument("视频帧成图缺少章节上下文".into()))?;
                let effective_ids = self
                    .video_preparation
                    .prepare_frame_image(
                        user_id,
                        PrepareVideoFrameImageInput {
                            project_id,
                            chapter_id,
                            prompt_id: *prompt_id,
                            generation_source: source.clone(),
                            reference_image_ids: reference_image_ids.clone(),
                            mode: if enforce_generation_locks {
                                VideoProviderValidationMode::Generate
                            } else {
                                VideoProviderValidationMode::Preview
                            },
                        },
                    )
                    .await?;
                if !enforce_generation_locks && effective_ids != reference_image_ids {
                    preview_notes
                        .push(format!("按边界帧连续性规则使用参考图：{:?}", effective_ids));
                }
                reference_image_ids = effective_ids;
                metadata_json =
                    attach_video_frame_reference_image_ids(metadata_json, &reference_image_ids)
                        .map_err(AppError::InvalidArgument)?;
            }
            let (config_result, reference_images_result) = futures::join!(
                host.resolve_image_config(config_id),
                self.collect_generated_reference_images_by_ids(
                    host,
                    project_id,
                    chapter_id,
                    video_frame_context.is_some(),
                    &reference_image_ids,
                ),
            );
            let config = config_result?;
            let reference_images = reference_images_result?;
            if !reference_images.is_empty() {
                ensure_batch_reference_image_backend(&config.backend)
                    .map_err(AppError::InvalidArgument)?;
                preview_notes.push(format!("参考图数量：{}", reference_images.len()));
            }
            let supported_sizes = image_sizes_from_json(&config.supported_sizes_json)?;
            let size = image_size_for_batch_item(&supported_sizes, item)
                .map_err(AppError::InvalidArgument)?;
            jobs.push(PreparedBatchImageJob {
                execution: BatchImageExecutionItem {
                    index,
                    request: ImageGenerationRequest {
                        prompt,
                        width: size.width,
                        height: size.height,
                        model: config.model.clone(),
                        reference_images,
                    },
                    image_type,
                    chapter_id,
                    panel_id,
                    metadata_json,
                    config,
                },
                preview_notes,
            });
        }
        Ok(jobs)
    }

    async fn collect_generated_reference_images_by_ids(
        &self,
        host: &dyn ImageGenerationHostPort,
        project_id: i64,
        chapter_id: Option<i64>,
        video_frame_scope: bool,
        image_ids: &[i64],
    ) -> Result<Vec<ImageReference>, AppError> {
        if image_ids.is_empty() {
            return Ok(Vec::new());
        }
        let allowed_project_ids = if video_frame_scope {
            let chapter_id = chapter_id.ok_or_else(|| {
                AppError::InvalidArgument(
                    "视频帧参考图缺少章节上下文，无法校验引用范围".to_string(),
                )
            })?;
            self.ensure_video_reference_images_available(
                project_id,
                chapter_id,
                Some(&json!(image_ids)),
            )
            .await?;
            self.video_asset_project_ids(project_id).await?
        } else {
            vec![project_id]
        };
        let images_by_id: HashMap<_, _> = self
            .generated_images_by_ids(image_ids)
            .await?
            .into_iter()
            .map(|image| (image.id, image))
            .collect();
        let mut references = Vec::with_capacity(image_ids.len());
        for (index, image_id) in image_ids.iter().copied().enumerate() {
            let image = images_by_id
                .get(&image_id)
                .ok_or_else(|| AppError::NotFound(format!("参考图不存在：#{image_id}")))?;
            if !allowed_project_ids.contains(&image.project_id) {
                let scope = if video_frame_scope {
                    "当前视频项目或其根文本项目"
                } else {
                    "当前项目"
                };
                return Err(AppError::InvalidArgument(format!(
                    "参考图 #{} 不属于{scope}",
                    image_id
                )));
            }
            references.push(
                host.read_reference_image(&format!("参考图 {}", index + 1), &image.file_path)?,
            );
        }
        Ok(references)
    }
}
