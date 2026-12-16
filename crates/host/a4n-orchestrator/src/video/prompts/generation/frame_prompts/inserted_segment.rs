use std::collections::HashMap;

use a4n_api_contract::video::VideoInsertedSegmentGenerationOptions;
use a4n_domain::source_text_hash;
use a4n_error::AppError;
use a4n_prompt::rendering::PromptRenderer;
use a4n_service_protocol::GenerationResultRef;
use a4n_video_contract::timeline::{
    INSERTED_SEGMENT_CHECKPOINT_KEY, INSERTED_SEGMENT_WORKFLOW_KIND, VIDEO_TIMELINE_SCOPE_TABLE,
};
use a4n_video_host_contract::timeline::{
    PrepareInsertedSegmentDraftInput, PreparedInsertedSegmentDraft,
    ValidateInsertedSegmentOutputInput,
};
use tokio_util::sync::CancellationToken;

use crate::{
    OrchestratorContext,
    workflow::{ClaimExclusiveWorkflowRunInput, UpsertWorkflowRunInput, WORKFLOW_STATUS_RUNNING},
};

use super::{
    RenderOrRestoreJsonWithValidationInput, VideoPromptChunk, VideoPromptProgress,
    VideoPromptStepProgress, render_or_restore_json_using, report_video_prompt_progress,
};

const INSERTED_SEGMENT_PROMPT_NAME: &str = "chapter_video_inserted_segment";

pub(in crate::video) async fn generate_inserted_segment_draft(
    service: &OrchestratorContext,
    user_id: i64,
    project_id: i64,
    chapter_id: i64,
    active_task_id: &str,
    root_project_id: i64,
    retry_of_task_id: Option<&str>,
    options: VideoInsertedSegmentGenerationOptions,
    prompt_renderer: &dyn PromptRenderer,
    mut progress: Option<VideoPromptProgress<'_>>,
    mut chunks: Option<VideoPromptChunk<'_>>,
    cancel_token: &CancellationToken,
) -> Result<GenerationResultRef, AppError> {
    if cancel_token.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    let PreparedInsertedSegmentDraft {
        business_key,
        workflow_mode,
        timeline_id,
        input_fingerprint,
        context,
    } = service
        .video_preparation
        .prepare_inserted_segment_draft(
            user_id,
            PrepareInsertedSegmentDraftInput {
                project_id,
                chapter_id,
                options,
            },
        )
        .await?;
    if cancel_token.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    // The same payload drives template rendering and the model context pack.
    let payload = context
        .packs
        .first()
        .and_then(|pack| pack.variants.first())
        .ok_or_else(|| AppError::ConfigError("插入片段模型请求缺少输入资料".into()))?;
    let variables = HashMap::from([("payload".into(), payload.canonical_content_json.clone())]);
    let revision = source_text_hash(&serde_json::to_string(&input_fingerprint)?);
    let workflow_run_id = service
        .claim_exclusive_workflow_run(ClaimExclusiveWorkflowRunInput {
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
                active_task_id: Some(active_task_id.into()),
                can_resume: true,
                resume_block_reason: None,
                error_message: None,
            },
            resume_from_task_id: retry_of_task_id.map(str::to_owned),
        })
        .await?
        .id;
    let result = async {
        if cancel_token.is_cancelled() {
            return Err(AppError::Cancelled);
        }
        report_video_prompt_progress(&mut progress, 10, 100, "已准备插入片段前后项和视觉锚点")?;
        render_or_restore_json_using(
            RenderOrRestoreJsonWithValidationInput {
                service,
                workflow_run_id,
                call_key: INSERTED_SEGMENT_CHECKPOINT_KEY.into(),
                call_order: 100,
                input_fingerprint_json: input_fingerprint,
                prompt_renderer,
                prompt_name: INSERTED_SEGMENT_PROMPT_NAME,
                project_id,
                variables: &variables,
                context_manifest: context,
                temperature: 0.45,
                cancel_token: Some(cancel_token),
                step: VideoPromptStepProgress::new(20, 100, "正在生成插入片段描述"),
                progress: &mut progress,
                chunks: &mut chunks,
                structured_progress: None,
                checkpoint_context: "插入片段草稿断点",
            },
            |raw| {
                service.video_preparation.validate_inserted_segment_output(
                    user_id,
                    ValidateInsertedSegmentOutputInput {
                        project_id,
                        workflow_run_id,
                        task_id: active_task_id.into(),
                        output: raw.into(),
                    },
                )
            },
            |draft| Ok(draft.clone()),
        )
        .await?;
        Ok(GenerationResultRef {
            kind: INSERTED_SEGMENT_CHECKPOINT_KEY.into(),
            id: workflow_run_id.to_string(),
            revision,
        })
    }
    .await;
    let result = service
        .finalize_workflow_result(workflow_run_id, result, "插入片段草稿生成")
        .await?;
    report_video_prompt_progress(
        &mut progress,
        100,
        100,
        "插入片段草稿已就绪，可提交到时间线",
    )?;
    Ok(result)
}
