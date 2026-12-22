use super::*;
use a4n_db::TransactionTrait;
use a4n_db::generation::GenerationTaskPersistenceError;
use a4n_domain::generation::GenerationTaskCheckpointRecord;
use a4n_domain::video_prompt::ChapterVideoPromptRecord;
use a4n_domain::workflow::{
    ClaimExclusiveWorkflowRunInput, UpsertWorkflowRunInput, WORKFLOW_STATUS_CANCELLED,
    WORKFLOW_STATUS_RUNNING,
};
use a4n_llm_context::{
    COMPRESSION_FULL_RAW, LlmContextLedger, LlmContextLedgerPackDraft, LlmContextLedgerPackInput,
    LlmContextManifest,
};
use a4n_video_contract::prompt_text::{
    MIN_PROVIDER_MOTION_PROMPT_CHARS, MIN_PROVIDER_VISUAL_PROMPT_CHARS,
};
use a4n_video_host_contract::model_call::{PreparedVideoModelCall, VideoModelValidator};
use a4n_video_host_contract::preparation::{
    BeginVideoPromptWorkflowInput, PrepareChapterVideoInput, PrepareReferenceMediaVideoInput,
    PrepareVideoFrameImageInput, PrepareVideoPromptSourceInput, PrepareVideoSegmentPlanSourceInput,
    PreparedChapterVideo, PreparedReferenceMediaVideo, PreparedVideoPromptSource,
    PreparedVideoSegmentPlanSource, ResolveVideoSegmentRecipeInput, ResolvedVideoSegmentRecipe,
    ValidateChapterVideosInput, ValidateVideoPromptReferencesInput, VideoPreparationPort,
};
use a4n_video_host_contract::timeline::{
    GenerateInsertedSegmentInput, INSERTED_SEGMENT_PROMPT_NAME, InsertedSegmentGenerationResult,
    InsertedSegmentHost,
};
use std::collections::BTreeSet;

use a4n_domain::video_prompt::{ChapterVideoPromptSyncDraft, ChapterVideoPromptSyncPolicy};

#[derive(Debug)]
pub struct PublishChapterVideoPromptsInput {
    pub project_id: i64,
    pub chapter_id: i64,
    pub drafts: Vec<ChapterVideoPromptSyncDraft>,
    pub policy: ChapterVideoPromptSyncPolicy,
}

impl VideoRecordApplication {
    pub async fn publish_chapter_prompts(
        &self,
        user_id: i64,
        input: PublishChapterVideoPromptsInput,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
        let txn = self.database.connection().begin().await?;
        a4n_db::collaboration::verify_project_permission(
            &txn,
            input.project_id,
            user_id,
            ProjectAccessRole::Editor,
        )
        .await?;
        a4n_db::generation::require_project_lifecycle_active(&txn, user_id, input.project_id)
            .await
            .map_err(a4n_db::video::VideoDbError::from)?;
        let run_ids = input
            .drafts
            .iter()
            .filter_map(|draft| draft.generation_trace.as_ref()?.workflow_run_id)
            .collect::<BTreeSet<_>>();
        for run_id in run_ids {
            let run = a4n_db::workflow::workflow_run_summary_by_id(&txn, run_id)
                .await
                .map_err(AppError::from)?;
            if run.project_id != Some(input.project_id) || run.chapter_id != Some(input.chapter_id)
            {
                return Err(AppError::InvalidArgument(format!(
                    "视频提示词生成记录的工作流 {run_id} 与当前项目或章节不一致"
                )));
            }
        }
        let rows = a4n_db::video::read_models::sync_chapter_video_prompts_in_transaction(
            &txn,
            input.project_id,
            input.chapter_id,
            input.drafts,
            input.policy,
        )
        .await?;
        txn.commit().await?;
        Ok(rows)
    }
}

#[async_trait::async_trait]
impl VideoPreparationPort for VideoRecordApplication {
    async fn prepare_frame_image(
        &self,
        user_id: i64,
        input: PrepareVideoFrameImageInput,
    ) -> Result<Vec<i64>, AppError> {
        self.verify_editor(input.project_id, user_id).await?;
        let db = self.database.executor();
        let prompt = a4n_db::video::read_models::chapter_video_prompt_by_id(db, input.prompt_id)
            .await?
            .ok_or_else(|| AppError::NotFound("视频帧提示词不存在".into()))?;
        if prompt.project_id != input.project_id || prompt.chapter_id != input.chapter_id {
            return Err(AppError::InvalidArgument("视频帧提示词不属于该章节".into()));
        }
        a4n_db::video::prompts::consistency::prepare_frame_prompt_image(
            db,
            &prompt,
            &input.generation_source,
            &input.reference_image_ids,
            input.mode == a4n_video_host_contract::VideoProviderValidationMode::Generate,
        )
        .await
        .map_err(AppError::from)
    }

    async fn generate_final_video_prompt(
        &self,
        user_id: i64,
        input: a4n_video_host_contract::final_prompt::GenerateFinalVideoPromptInput<'_>,
        host: &mut dyn a4n_video_host_contract::final_prompt::FinalVideoPromptHost,
    ) -> Result<ChapterVideoPromptRecord, AppError> {
        self.run_final_video_prompt(user_id, input, host).await
    }

    async fn generate_frame_prompt(
        &self,
        user_id: i64,
        input: a4n_video_host_contract::frame_generation::GenerateFramePromptInput<'_>,
        host: &mut dyn a4n_video_host_contract::frame_generation::FramePromptHost,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
        self.run_frame_prompt(user_id, input, host).await
    }

    async fn generate_video_segment_plan(
        &self,
        user_id: i64,
        input: a4n_video_host_contract::segment_plan::GenerateVideoSegmentPlanInput<'_>,
        host: &mut dyn a4n_video_host_contract::segment_plan::SegmentPlanHost,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
        self.run_segment_plan(user_id, input, host).await
    }

    async fn prepare_chapter_video(
        &self,
        user_id: i64,
        input: PrepareChapterVideoInput,
    ) -> Result<PreparedChapterVideo, AppError> {
        self.prepare_chapter_video_from_records(user_id, input)
            .await
    }

    async fn prepare_reference_media_video(
        &self,
        user_id: i64,
        input: PrepareReferenceMediaVideoInput<'_>,
    ) -> Result<PreparedReferenceMediaVideo, AppError> {
        self.prepare_reference_media(user_id, input).await
    }

    async fn validate_chapter_videos(
        &self,
        user_id: i64,
        input: ValidateChapterVideosInput,
    ) -> Result<Vec<i64>, AppError> {
        self.validate_chapter_video_batch(user_id, input).await
    }

    async fn resolve_video_segment_recipe(
        &self,
        user_id: i64,
        input: ResolveVideoSegmentRecipeInput,
    ) -> Result<ResolvedVideoSegmentRecipe, AppError> {
        VideoRecordApplication::resolve_video_segment_recipe(self, user_id, input).await
    }

    async fn validate_video_prompt_references(
        &self,
        user_id: i64,
        input: ValidateVideoPromptReferencesInput,
    ) -> Result<(), AppError> {
        self.verify_editor(input.project_id, user_id).await?;
        if input.reference_image_ids.is_empty() {
            return Ok(());
        }
        let ids = serde_json::json!(input.reference_image_ids);
        a4n_db::video::read_models::video_reference_images_for_editor(
            self.database.executor(),
            user_id,
            input.project_id,
            Some(input.chapter_id),
            Some(&ids),
        )
        .await
        .map(|_| ())
        .map_err(AppError::from)
    }

    async fn prepare_video_prompt_source(
        &self,
        user_id: i64,
        input: PrepareVideoPromptSourceInput,
    ) -> Result<PreparedVideoPromptSource, AppError> {
        VideoRecordApplication::prepare_video_prompt_source(self, user_id, input).await
    }

    async fn begin_video_prompt_workflow(
        &self,
        user_id: i64,
        input: BeginVideoPromptWorkflowInput,
    ) -> Result<a4n_domain::workflow::WorkflowRunSummary, AppError> {
        let project_id = input.claim.run.project_id.ok_or_else(|| {
            AppError::InvalidArgument("视频提示词 workflow 缺少 project_id".into())
        })?;
        self.verify_editor(project_id, user_id).await?;
        a4n_db::workflow::claim_exclusive_workflow_run_summary(
            self.database.executor(),
            input.claim,
        )
        .await
        .map_err(AppError::from)
    }

    async fn prepare_video_segment_plan_source(
        &self,
        user_id: i64,
        input: PrepareVideoSegmentPlanSourceInput,
    ) -> Result<PreparedVideoSegmentPlanSource, AppError> {
        VideoRecordApplication::prepare_video_segment_plan_source(self, user_id, input).await
    }

    async fn list_video_prompt_summaries(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<Vec<a4n_domain::video_prompt::ChapterVideoPromptSummary>, AppError> {
        VideoRecordApplication::list_video_prompt_summaries(self, user_id, project_id, chapter_id)
            .await
    }

    async fn generate_inserted_segment_draft(
        &self,
        user_id: i64,
        input: GenerateInsertedSegmentInput,
        host: &mut dyn InsertedSegmentHost,
    ) -> Result<InsertedSegmentGenerationResult, AppError> {
        let GenerateInsertedSegmentInput {
            project_id,
            chapter_id,
            root_project_id,
            active_task_id,
            retry_of_task_id,
            options,
        } = input;
        let task = self
            .live_inserted_segment_task(user_id, project_id, &active_task_id)
            .await?;
        if task.root_project_id != Some(root_project_id) {
            return Err(AppError::Forbidden("插入片段生成任务的根项目不匹配".into()));
        }
        let PreparedInsertedSegmentDraft {
            business_key,
            workflow_mode,
            timeline_id,
            input_fingerprint,
            context,
        } = self
            .prepare_inserted_segment_draft(user_id, project_id, chapter_id, options)
            .await?;
        let payload = context
            .packs
            .first()
            .and_then(|pack| pack.variants.first())
            .ok_or_else(|| AppError::ConfigError("插入片段模型请求缺少输入资料".into()))?;
        let variables = HashMap::from([("payload".into(), payload.canonical_content_json.clone())]);
        let revision = source_text_hash(&serde_json::to_string(&input_fingerprint)?);
        let workflow_run_id = host
            .begin(ClaimExclusiveWorkflowRunInput {
                run: UpsertWorkflowRunInput {
                    business_key,
                    workflow_kind: INSERTED_SEGMENT_WORKFLOW_KIND.into(),
                    project_id: Some(project_id),
                    root_project_id: Some(root_project_id),
                    source_snapshot_id: None,
                    scope_table: Some(VIDEO_TIMELINE_SCOPE_TABLE.into()),
                    scope_id: Some(timeline_id),
                    chapter_id: Some(chapter_id),
                    mode: Some(workflow_mode.as_str().into()),
                    input_fingerprint_json: Some(input_fingerprint.clone()),
                    status: WORKFLOW_STATUS_RUNNING.into(),
                    current_step_key: Some(INSERTED_SEGMENT_CHECKPOINT_KEY.into()),
                    active_task_id: Some(active_task_id.clone()),
                    can_resume: true,
                    resume_block_reason: None,
                    error_message: None,
                },
                resume_from_task_id: retry_of_task_id,
            })
            .await?;
        let trace = host
            .model(
                PreparedVideoModelCall {
                    prompt_name: INSERTED_SEGMENT_PROMPT_NAME.into(),
                    variables,
                    context_manifest: context,
                    fingerprint: input_fingerprint,
                    call_key: INSERTED_SEGMENT_CHECKPOINT_KEY.into(),
                    call_order: 100,
                    temperature: 0.45,
                    checkpoint_context: "插入片段草稿断点".into(),
                },
                &mut InsertedSegmentValidator {
                    service: self,
                    user_id,
                    project_id,
                    workflow_run_id,
                    task_id: &active_task_id,
                },
            )
            .await?;
        if trace.workflow_run_id != Some(workflow_run_id)
            || trace.prompt_name != INSERTED_SEGMENT_PROMPT_NAME
        {
            return Err(AppError::ConfigError(
                "插入片段模型回执与当前工作流不匹配".into(),
            ));
        }
        Ok(InsertedSegmentGenerationResult {
            workflow_run_id,
            revision,
        })
    }
}

struct PreparedInsertedSegmentDraft {
    business_key: String,
    workflow_mode: a4n_video_contract::VideoSegmentWorkflowModeV1,
    timeline_id: i64,
    input_fingerprint: Value,
    context: LlmContextManifest,
}

struct InsertedSegmentValidator<'a> {
    service: &'a VideoRecordApplication,
    user_id: i64,
    project_id: i64,
    workflow_run_id: i64,
    task_id: &'a str,
}

#[async_trait::async_trait]
impl VideoModelValidator for InsertedSegmentValidator<'_> {
    async fn validate(&mut self, raw: &str) -> Result<Value, AppError> {
        self.service
            .validate_inserted_segment_output(
                self.user_id,
                self.project_id,
                self.workflow_run_id,
                self.task_id,
                raw,
            )
            .await
    }
}

impl VideoRecordApplication {
    async fn prepare_inserted_segment_draft(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
        options: a4n_video_contract::timeline::VideoInsertedSegmentGenerationOptions,
    ) -> Result<PreparedInsertedSegmentDraft, AppError> {
        options.validate()?;
        self.verify_editor(project_id, user_id).await?;
        let source = self
            .chapter_source(project_id, chapter_id, "生成插入片段草稿", false)
            .await?;
        let source_content_sha256 = source_text_hash(&source.content);
        if !options.reference_image_ids.is_empty() {
            a4n_db::video::read_models::validated_video_reference_image_records(
                self.database.connection(),
                project_id,
                Some(chapter_id),
                Some(&json!(options.reference_image_ids)),
            )
            .await?;
        }
        let snapshot = self
            .load_inserted_segment_snapshot(project_id, chapter_id, options.timeline_id)
            .await?;
        if snapshot.timeline.revision != options.expected_timeline_revision {
            return Err(timeline_revision_conflict(
                snapshot.timeline.revision,
                options.expected_timeline_revision,
            ));
        }
        let gap = options.gap();
        let order = a4n_db::video::active_timeline_order(&snapshot).map_err(|error| {
            AppError::InvalidState {
                current: error.to_string(),
                operation: "校验插入片段时间线间隙".to_string(),
            }
        })?;
        timeline_gap_index(&order, gap)
            .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
        let gap_key = gap
            .canonical_key()
            .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
        let neighbor =
            inserted_segment_neighbor_context(self, &snapshot, &source_content_sha256, gap).await?;
        let previous_video = neighbor.previous.get("video");
        let previous_tail_image_id = previous_video
            .and_then(|video| video.get("tail_frame_image_id"))
            .and_then(Value::as_i64);
        let (guidance_mode, continuity_source_video_id) = if previous_tail_image_id.is_some() {
            (
                VideoSegmentGuidanceModeV1::Continuity,
                previous_video
                    .and_then(|video| video.get("video_id"))
                    .and_then(Value::as_i64),
            )
        } else if !options.reference_image_ids.is_empty() {
            (VideoSegmentGuidanceModeV1::Keyframes, None)
        } else if options.allow_without_visual_anchor {
            (VideoSegmentGuidanceModeV1::None, None)
        } else {
            return Err(AppError::InvalidArgument(
                "插入片段没有可用的前项尾帧或参考图；请补充视觉锚点，或明确允许纯文本生成"
                    .to_string(),
            ));
        };
        let workflow_mode = inserted_segment_workflow_mode(guidance_mode)?;
        let prompt_language = PromptOutputLanguage::from_code(&options.prompt_output_language)?;
        let mut duration_options = options.duration_secs_options;
        duration_options.sort_unstable();
        duration_options.dedup();
        let fingerprint = InsertedSegmentWorkflowFingerprint {
            schema_version: 1,
            workflow_kind: INSERTED_SEGMENT_WORKFLOW_KIND.to_string(),
            project_id,
            chapter_id,
            source_content_sha256,
            context_sha256: neighbor.sha256,
            timeline_id: options.timeline_id,
            timeline_revision: options.expected_timeline_revision,
            gap,
            payload: InsertedSegmentPayload {
                user_prompt: options.user_prompt.trim().to_string(),
                style: options.style.trim().to_string(),
                prompt_output_language: prompt_language.as_str().to_string(),
                constraints: InsertedSegmentConstraints {
                    selected_duration_secs: options.duration_secs,
                    duration_secs_options: duration_options,
                    aspect_ratio: options.aspect_ratio,
                    guidance_mode,
                    continuity_source_video_id,
                    reference_image_ids: options.reference_image_ids,
                },
            },
        };
        let payload = json!({
            "chapter": {
                "project_id": project_id,
                "chapter_id": chapter_id,
                "summary": source.summary,
                "content_sha256": fingerprint.source_content_sha256,
                "content_excerpt": content_excerpt(&source.content),
            },
            "timeline": {
                "timeline_id": fingerprint.timeline_id,
                "expected_revision": fingerprint.timeline_revision,
                "previous_item_id": gap.previous_item_id,
                "next_item_id": gap.next_item_id,
            },
            "previous_item": neighbor.previous,
            "next_item": neighbor.next,
            "user_prompt": fingerprint.payload.user_prompt,
            "style": fingerprint.payload.style,
            "prompt_output_language": prompt_language.as_str(),
            "prompt_output_language_instruction": prompt_language.instruction(),
            "visual_prompt_required_sections": prompt_language.visual_sections(),
            "motion_prompt_required_sections": prompt_language.motion_sections(),
            "visual_prompt_min_chars": MIN_PROVIDER_VISUAL_PROMPT_CHARS,
            "motion_prompt_min_chars": MIN_PROVIDER_MOTION_PROMPT_CHARS,
            "constraints": fingerprint.payload.constraints,
        });
        let business_key = format!(
            "{INSERTED_SEGMENT_WORKFLOW_KIND}:{project_id}:{chapter_id}:timeline:{}:gap:{}:{gap_key}",
            fingerprint.timeline_id, fingerprint.timeline_revision,
        );
        let mut ledger = LlmContextLedger::new();
        ledger.add_pack(LlmContextLedgerPackInput {
            scope_kind: "chapter".into(),
            pack_kind: "video_inserted_segment_context".into(),
            source_refs_json: Some(json!({
                "chapter_id": chapter_id,
                "timeline_id": fingerprint.timeline_id,
                "timeline_revision": fingerprint.timeline_revision,
                "context_sha256": fingerprint.context_sha256,
            })),
            config_identity_json: json!({"schema_version": 1}),
            required: true,
            stable_prefix: false,
            variants: vec![LlmContextLedgerPackDraft::new(
                COMPRESSION_FULL_RAW,
                payload,
            )],
        })?;
        let context = ledger.into_manifest("根据提供的资料生成当前时间线位置的插入片段。", None);
        Ok(PreparedInsertedSegmentDraft {
            business_key,
            workflow_mode,
            timeline_id: fingerprint.timeline_id,
            input_fingerprint: serde_json::to_value(&fingerprint)?,
            context,
        })
    }

    async fn validate_inserted_segment_output(
        &self,
        user_id: i64,
        project_id: i64,
        workflow_run_id: i64,
        task_id: &str,
        output: &str,
    ) -> Result<Value, AppError> {
        let task = self
            .live_inserted_segment_task(user_id, project_id, task_id)
            .await?;
        if task.workflow_run_id != Some(workflow_run_id) {
            return Err(AppError::Forbidden(
                "插入片段工作流与当前生成任务不匹配".into(),
            ));
        }
        let run =
            a4n_db::workflow::workflow_run_summary_by_id(self.database.executor(), workflow_run_id)
                .await?;
        if run.workflow_kind != INSERTED_SEGMENT_WORKFLOW_KIND
            || run.project_id != Some(project_id)
            || run.active_task_id.as_deref() != Some(task_id)
            || run.status != WORKFLOW_STATUS_RUNNING
        {
            if run.status == WORKFLOW_STATUS_CANCELLED {
                return Err(AppError::Cancelled);
            }
            return Err(AppError::Forbidden(
                "插入片段工作流已脱离当前生成任务".into(),
            ));
        }
        let invalid_fingerprint = |error: AppError| AppError::InvalidState {
            current: error.to_string(),
            operation: "读取已绑定插入片段的输出约束".into(),
        };
        let fingerprint = inserted_workflow_fingerprint(
            &run,
            run.input_fingerprint_json
                .as_ref()
                .ok_or_else(|| AppError::InvalidState {
                    current: "missing_inserted_segment_fingerprint".into(),
                    operation: "校验插入片段草稿".into(),
                })?,
        )
        .map_err(invalid_fingerprint)?;
        let language = PromptOutputLanguage::from_code(&fingerprint.payload.prompt_output_language)
            .map_err(|error| invalid_fingerprint(error.into()))?;
        Ok(serde_json::to_value(
            InsertedSegmentDraft::parse_and_validate(output, language)?,
        )?)
    }
    async fn live_inserted_segment_task(
        &self,
        user_id: i64,
        project_id: i64,
        task_id: &str,
    ) -> Result<GenerationTaskCheckpointRecord, AppError> {
        let task =
            a4n_db::generation::load_generation_task_checkpoint(self.database.executor(), task_id)
                .await
                .map_err(|error| match error {
                    GenerationTaskPersistenceError::InvalidArgument(message) => {
                        AppError::InvalidArgument(message)
                    }
                    GenerationTaskPersistenceError::NotFound(message) => {
                        AppError::NotFound(message)
                    }
                    other => AppError::Internal(other.into()),
                })?;
        if task.requested_by_user_id != user_id
            || task.project_id != Some(project_id)
            || task.root_project_id.is_none()
            || task.target_kind.as_deref() != Some("video_prompt_inserted_segment")
        {
            return Err(AppError::Forbidden(
                "生成任务不属于当前项目的插入片段操作".into(),
            ));
        }
        if matches!(
            task.status.as_str(),
            "cancelling" | WORKFLOW_STATUS_CANCELLED
        ) {
            return Err(AppError::Cancelled);
        }
        if task.status != WORKFLOW_STATUS_RUNNING {
            return Err(AppError::InvalidState {
                current: task.status,
                operation: "执行插入片段工作流".into(),
            });
        }
        Ok(task)
    }
}

fn content_excerpt(content: &str) -> String {
    let trimmed = content.trim();
    let mut chars = trimmed.chars();
    let excerpt = chars.by_ref().take(6000).collect::<String>();
    if chars.next().is_some() {
        format!("{excerpt}…")
    } else {
        excerpt
    }
}
