use super::*;
use a4n_domain::video_prompt::ChapterVideoPromptRecord;

impl OrchestratorContext {
    pub(in crate::video) async fn generate_chapter_video_frame_prompts_validated(
        &self,
        context: VideoPromptApplicationContext<'_>,
        input: GenerateChapterVideoPromptInput,
        progress: Option<VideoPromptProgress<'_>>,
        chunks: Option<VideoPromptChunk<'_>>,
        cancel_token: CancellationToken,
    ) -> Result<Vec<ChapterVideoPromptSummary>, AppError> {
        self.generate_chapter_video_prompt_stage(
            context,
            input,
            PromptGenerationStage::Frame,
            progress,
            chunks,
            cancel_token,
        )
        .await
    }

    pub(in crate::video) async fn generate_chapter_video_segment_plan_validated(
        &self,
        context: VideoPromptApplicationContext<'_>,
        input: GenerateChapterVideoPromptInput,
        progress: Option<VideoPromptProgress<'_>>,
        chunks: Option<VideoPromptChunk<'_>>,
        cancel_token: CancellationToken,
    ) -> Result<Vec<ChapterVideoPromptSummary>, AppError> {
        self.generate_chapter_video_prompt_stage(
            context,
            input,
            PromptGenerationStage::Segment,
            progress,
            chunks,
            cancel_token,
        )
        .await
    }

    pub(in crate::video) async fn generate_chapter_video_prompts_validated(
        &self,
        context: VideoPromptApplicationContext<'_>,
        input: GenerateChapterVideoPromptInput,
        progress: Option<VideoPromptProgress<'_>>,
        chunks: Option<VideoPromptChunk<'_>>,
        cancel_token: CancellationToken,
    ) -> Result<Vec<ChapterVideoPromptSummary>, AppError> {
        self.generate_chapter_video_prompt_stage(
            context,
            input,
            PromptGenerationStage::Video,
            progress,
            chunks,
            cancel_token,
        )
        .await
    }

    async fn generate_chapter_video_prompt_stage(
        &self,
        context: VideoPromptApplicationContext<'_>,
        input: GenerateChapterVideoPromptInput,
        stage: PromptGenerationStage,
        mut progress: Option<VideoPromptProgress<'_>>,
        chunks: Option<VideoPromptChunk<'_>>,
        cancel_token: CancellationToken,
    ) -> Result<Vec<ChapterVideoPromptSummary>, AppError> {
        report_progress(&mut progress, 0, 100, "正在检查章节和生成参数")?;
        check_cancelled(&cancel_token)?;
        let spec = generation_spec(stage);
        let prepared = self
            .prepare_video_prompt_generation(context.video_config, input, stage, spec)
            .await?;
        let result = self
            .execute_video_prompt_generation_stage(
                context.prompt_renderer,
                &prepared,
                stage,
                &mut progress,
                chunks,
                &cancel_token,
            )
            .await;
        let rows = self
            .finalize_workflow_result(prepared.workflow_run_id, result, "视频提示词生成")
            .await?;
        Ok(rows.iter().map(ChapterVideoPromptSummary::from).collect())
    }

    async fn prepare_video_prompt_generation(
        &self,
        video_config: &dyn a4n_video_host_contract::VideoPromptGenerationHostPort,
        input: GenerateChapterVideoPromptInput,
        stage: PromptGenerationStage,
        spec: GenerationSpec,
    ) -> Result<PreparedGeneration, AppError> {
        let GenerateChapterVideoPromptInput {
            user_id,
            project_id,
            chapter_id,
            active_task_id,
            root_project_id,
            retry_of_task_id,
            mut options,
        } = input;
        let active_task_id = active_task_id.ok_or_else(|| AppError::InvalidState {
            current: "video_prompt_generation_without_task_owner".to_string(),
            operation: "启动视频提示词工作流".to_string(),
        })?;
        let root_project_id = root_project_id.ok_or_else(|| AppError::InvalidState {
            current: "video_prompt_generation_without_root_project".to_string(),
            operation: "启动视频提示词工作流".to_string(),
        })?;
        self.verify_project_permission(project_id, user_id, ProjectAccessRole::Editor)
            .await?;
        let (source_bundle, segment_recipe) = futures::join!(
            self.project_chapter_video_source(project_id, chapter_id, spec.operation, true),
            self.resolve_segment_recipe_options(project_id, chapter_id, stage, &mut options),
        );
        let source_bundle = source_bundle?;
        if source_bundle.source.content.trim().is_empty() {
            return Err(AppError::InvalidArgument(
                spec.empty_content_message.to_string(),
            ));
        }
        let segment_recipe = segment_recipe?;
        let workflow_mode = ensure_video_workflow_mode_for_stage(&options, stage)?;
        let mut options = validate_generate_prompt_options(options, &workflow_mode)?;
        options.target_shot_number = segment_recipe.as_ref().map(|recipe| recipe.segment_number);
        options.segment_recipe = segment_recipe;
        let (config, reference_access) = futures::join!(
            async {
                if workflow_mode != chapter_video_prompt::WORKFLOW_MODE_CHAT_VIDEO {
                    video_config.resolve_video_config().await.map(Some)
                } else {
                    Ok::<Option<VideoProviderConfig>, AppError>(None)
                }
            },
            self.verify_video_reference_image_access(
                user_id,
                project_id,
                chapter_id,
                &options.reference_image_ids,
            ),
        );
        let config = config?;
        reference_access?;
        if let Some(config) = config {
            apply_duration_capability(&config, &mut options)?;
        }
        let variables = build_video_prompt_vars(
            project_id,
            chapter_id,
            &source_bundle.chapter,
            &source_bundle.source,
            &options,
        )?;
        let workflow_run = self
            .begin_video_prompt_workflow_validated(
                spec.workflow_kind,
                project_id,
                chapter_id,
                &workflow_mode,
                spec.workflow_step_key,
                &source_bundle.source,
                &options,
                &active_task_id,
                root_project_id,
                retry_of_task_id.as_deref(),
            )
            .await?;
        options.workflow_run_id = Some(workflow_run.id);
        Ok(PreparedGeneration {
            user_id,
            project_id,
            chapter_id,
            workflow_mode,
            source: source_bundle.source,
            variables,
            options,
            workflow_run_id: workflow_run.id,
        })
    }

    async fn resolve_segment_recipe_options(
        &self,
        project_id: i64,
        chapter_id: i64,
        stage: PromptGenerationStage,
        options: &mut VideoPromptGenerationOptions,
    ) -> Result<Option<VideoSegmentExecutionRecipeV1>, AppError> {
        if matches!(stage, PromptGenerationStage::Segment) {
            if options.segment_plan_prompt_id.is_some() || options.target_segment.is_some() {
                return Err(AppError::InvalidArgument(
                    "生成共享片段规划时不能指定片段规划 ID 或目标片段".to_string(),
                ));
            }
            return Ok(None);
        }
        if options.target_narrative_unit_index.is_some() {
            return Err(AppError::InvalidArgument(
                "target_narrative_unit_index 只能用于生成片段规划".to_string(),
            ));
        }
        let plan_id = options.segment_plan_prompt_id.ok_or_else(|| {
            AppError::InvalidArgument("片段卡片生成必须明确提供 segment_plan_prompt_id".to_string())
        })?;
        let plan = self
            .require_current_shared_segment_plan(project_id, chapter_id, plan_id)
            .await?;
        let plan_style = plan
            .style
            .as_deref()
            .map(str::trim)
            .filter(|style| !style.is_empty())
            .ok_or_else(|| AppError::InvalidArgument("当前片段规划缺少 style".to_string()))?;
        let target_segment = options.target_segment.as_ref().ok_or_else(|| {
            AppError::InvalidArgument("片段卡片生成必须明确提供稳定片段目标".to_string())
        })?;
        let target = resolve_video_segment_number(
            plan.metadata_json.as_ref(),
            &target_segment.source_shot_id,
            target_segment.segment_index_in_shot,
        )
        .map_err(AppError::InvalidArgument)?;
        let recipe =
            video_segment_recipes_for_plan_from_metadata(plan.metadata_json.as_ref(), plan_style)
                .map_err(AppError::InvalidArgument)?
                .into_iter()
                .find(|recipe| recipe.segment_number == target)
                .ok_or_else(|| {
                    AppError::InvalidArgument(format!("当前片段规划缺少片段 {target} 的执行方案"))
                })?;
        if recipe.workflow_mode == VideoSegmentWorkflowModeV1::ReferenceMedia {
            return Err(AppError::InvalidArgument(
                "参考媒体方案应直接使用参考媒体生成入口，不能生成普通帧或视频提示词".to_string(),
            ));
        }
        if matches!(stage, PromptGenerationStage::Frame)
            && recipe.workflow_mode.as_str() == chapter_video_prompt::WORKFLOW_MODE_CHAT_VIDEO
        {
            return Err(AppError::InvalidArgument(
                "Chat 方案不需要帧提示词，请直接生成当前片段的最终提示词".to_string(),
            ));
        }
        if matches!(stage, PromptGenerationStage::Video) {
            recipe
                .validate_generation_ready()
                .map_err(AppError::InvalidArgument)?;
        }
        if matches!(stage, PromptGenerationStage::Frame)
            && recipe.guidance_mode == a4n_video_contract::VideoSegmentGuidanceModeV1::Continuity
        {
            return Err(AppError::InvalidArgument(
                "当前片段使用尾帧续接；如需生成本片段的首帧提示词，请先将首帧来源切换为独立生成"
                    .into(),
            ));
        }
        options.workflow_mode = Some(recipe.workflow_mode.as_str().to_string());
        options.style.clone_from(&recipe.style);
        options
            .prompt_output_language
            .clone_from(&recipe.prompt_output_language);
        options.duration_secs = recipe.duration_secs;
        options
            .duration_secs_options
            .clone_from(&recipe.duration_secs_options);
        options.aspect_ratio.clone_from(&recipe.aspect_ratio);
        options
            .reference_image_ids
            .clone_from(&recipe.reference_image_ids);
        options
            .video_library_image_ids
            .clone_from(&recipe.video_library_image_ids);
        Ok(Some(recipe))
    }

    async fn execute_video_prompt_generation_stage(
        &self,
        prompt_renderer: &dyn PromptRenderer,
        prepared: &PreparedGeneration,
        stage: PromptGenerationStage,
        progress: &mut Option<VideoPromptProgress<'_>>,
        chunks: Option<VideoPromptChunk<'_>>,
        cancel_token: &CancellationToken,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
        report_progress(
            progress,
            10,
            100,
            generation_prepare_message(&prepared.workflow_mode, stage),
        )?;
        check_cancelled(cancel_token)?;
        let source = ChapterVideoSourceContext {
            content: &prepared.source.content,
            summary: prepared.source.summary.as_deref(),
            analysis: prepared.source.analysis.as_ref(),
        };
        let input = ChapterVideoPromptStageInput {
            user_id: prepared.user_id,
            project_id: prepared.project_id,
            chapter_id: prepared.chapter_id,
            workflow_mode: &prepared.workflow_mode,
            source,
            prompt_renderer,
            variables: &prepared.variables,
            options: prepared.options.clone(),
            cancel_token: Some(cancel_token),
        };
        match stage {
            PromptGenerationStage::Frame => {
                self.generate_chapter_frame_prompts_for_mode(input, chunks, progress.take())
                    .await
            }
            PromptGenerationStage::Segment => {
                self.generate_chapter_segment_plan(input, chunks, progress.take())
                    .await
            }
            PromptGenerationStage::Video => {
                self.generate_chapter_video_prompts_for_mode(input, chunks, progress.take())
                    .await
            }
        }
    }

    pub async fn list_chapter_video_prompts_validated(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<Vec<ChapterVideoPromptSummary>, AppError> {
        self.verify_project_permission(project_id, user_id, ProjectAccessRole::Editor)
            .await?;
        self.project_chapter_video_source(project_id, chapter_id, "查看视频提示词", false)
            .await?;
        let mut result = Vec::new();
        for row in self
            .chapter_video_prompts_for_chapter(project_id, chapter_id)
            .await?
        {
            let row = a4n_db::video::read_models::with_video_plan_source_sync(
                self.database.executor(),
                row,
            )
            .await
            .map_err(video_db_error)?;
            result.push(ChapterVideoPromptSummary::from(&row));
        }
        Ok(result)
    }

    #[cfg(test)]
    pub(in crate::video) async fn current_shared_segment_plan(
        &self,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<ChapterVideoPromptRecord, AppError> {
        let source_hash = self
            .current_video_source_hash(project_id, chapter_id)
            .await?;
        a4n_db::video::read_models::completed_shared_segment_plan_for_source_hash(
            self.database.executor(),
            project_id,
            chapter_id,
            &source_hash,
        )
        .await?
        .ok_or_else(|| AppError::InvalidArgument("当前章节没有可用的共享片段规划".to_string()))
    }

    pub(in crate::video) async fn require_current_shared_segment_plan(
        &self,
        project_id: i64,
        chapter_id: i64,
        prompt_id: i64,
    ) -> Result<ChapterVideoPromptRecord, AppError> {
        let (prompt_result, current_source_hash_result) = futures::join!(
            self.chapter_video_prompt(prompt_id),
            self.current_video_source_hash(project_id, chapter_id),
        );
        let prompt = prompt_result?;
        a4n_db::video::read_models::validate_current_shared_segment_plan(
            self.database.executor(),
            &prompt,
            project_id,
            chapter_id,
            &current_source_hash_result?,
        )
        .await?;
        self.with_video_plan_source_sync(prompt).await
    }

    async fn with_video_plan_source_sync(
        &self,
        row: ChapterVideoPromptRecord,
    ) -> Result<ChapterVideoPromptRecord, AppError> {
        a4n_db::video::read_models::with_video_plan_source_sync(self.database.executor(), row)
            .await
            .map_err(video_db_error)
    }

    async fn current_video_source_hash(
        &self,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<String, AppError> {
        Ok(source_content_sha256(
            &self
                .project_chapter_video_source(project_id, chapter_id, "读取当前共享片段规划", false)
                .await?
                .source
                .content,
        ))
    }

    async fn verify_video_reference_image_access(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
        reference_image_ids: &[i64],
    ) -> Result<(), AppError> {
        if reference_image_ids.is_empty() {
            return Ok(());
        }
        let project_ids = self
            .validated_video_reference_images(
                project_id,
                Some(chapter_id),
                Some(&json!(reference_image_ids)),
            )
            .await?
            .into_iter()
            .map(|image| image.project_id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        self.verify_project_permissions(&project_ids, user_id, ProjectAccessRole::Editor)
            .await
    }
}
