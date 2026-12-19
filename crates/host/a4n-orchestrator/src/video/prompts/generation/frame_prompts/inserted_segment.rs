use a4n_api_contract::video::VideoInsertedSegmentGenerationOptions;
use a4n_domain::video_prompt::PreparedVideoPromptGenerationTrace;
use a4n_domain::workflow::{ClaimExclusiveWorkflowRunInput, WORKFLOW_STATUS_RUNNING};
use a4n_error::AppError;
use a4n_prompt::rendering::PromptRenderer;
use a4n_service_protocol::GenerationResultRef;
use a4n_video_contract::timeline::{
    INSERTED_SEGMENT_CHECKPOINT_KEY, INSERTED_SEGMENT_WORKFLOW_KIND, VIDEO_TIMELINE_SCOPE_TABLE,
};
use a4n_video_host_contract::model_call::{PreparedVideoModelCall, VideoModelValidator};
use a4n_video_host_contract::timeline::{
    GenerateInsertedSegmentInput, INSERTED_SEGMENT_PROMPT_NAME, InsertedSegmentHost,
};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::OrchestratorContext;

use super::{
    VideoPromptChunk, VideoPromptProgress, VideoPromptStepProgress, WorkerModelExecution,
    render_or_restore_prepared_worker_model, report_video_prompt_progress,
};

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
    progress: Option<VideoPromptProgress<'_>>,
    chunks: Option<VideoPromptChunk<'_>>,
    cancel_token: &CancellationToken,
) -> Result<GenerationResultRef, AppError> {
    if cancel_token.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    let mut host = InsertedModelHost {
        service,
        project_id,
        chapter_id,
        root_project_id,
        active_task_id,
        retry_of_task_id,
        prompt_renderer,
        progress,
        chunks,
        cancel_token,
        registered: None,
    };
    let output = service
        .video_preparation
        .generate_inserted_segment_draft(
            user_id,
            GenerateInsertedSegmentInput {
                project_id,
                chapter_id,
                root_project_id,
                active_task_id: active_task_id.into(),
                retry_of_task_id: retry_of_task_id.map(str::to_owned),
                options,
            },
            &mut host,
        )
        .await?;
    if host.registered.as_ref().map(|(id, _)| *id) != Some(output.workflow_run_id) {
        return Err(AppError::ConfigError(
            "插入片段 Worker 返回了不匹配的工作流".into(),
        ));
    }
    Ok(GenerationResultRef {
        kind: INSERTED_SEGMENT_CHECKPOINT_KEY.into(),
        id: output.workflow_run_id.to_string(),
        revision: output.revision,
    })
}

struct InsertedModelHost<'a, 'progress, 'chunk> {
    service: &'a OrchestratorContext,
    project_id: i64,
    chapter_id: i64,
    root_project_id: i64,
    active_task_id: &'a str,
    retry_of_task_id: Option<&'a str>,
    prompt_renderer: &'a dyn PromptRenderer,
    progress: Option<VideoPromptProgress<'progress>>,
    chunks: Option<VideoPromptChunk<'chunk>>,
    cancel_token: &'a CancellationToken,
    registered: Option<(i64, Value)>,
}

#[async_trait::async_trait]
impl InsertedSegmentHost for InsertedModelHost<'_, '_, '_> {
    async fn begin(&mut self, input: ClaimExclusiveWorkflowRunInput) -> Result<i64, AppError> {
        if self.cancel_token.is_cancelled() {
            return Err(AppError::Cancelled);
        }
        let run = &input.run;
        if self.registered.is_some()
            || run.workflow_kind != INSERTED_SEGMENT_WORKFLOW_KIND
            || run.project_id != Some(self.project_id)
            || run.root_project_id != Some(self.root_project_id)
            || run.chapter_id != Some(self.chapter_id)
            || run.scope_table.as_deref() != Some(VIDEO_TIMELINE_SCOPE_TABLE)
            || run.active_task_id.as_deref() != Some(self.active_task_id)
            || run.status != WORKFLOW_STATUS_RUNNING
            || run.current_step_key.as_deref() != Some(INSERTED_SEGMENT_CHECKPOINT_KEY)
            || input.resume_from_task_id.as_deref() != self.retry_of_task_id
        {
            return Err(AppError::Forbidden(
                "插入片段 Worker 的工作流登记与当前任务不匹配".into(),
            ));
        }
        let fingerprint = run
            .input_fingerprint_json
            .clone()
            .ok_or_else(|| AppError::ConfigError("插入片段工作流缺少指纹".into()))?;
        let id = self.service.claim_exclusive_workflow_run(input).await?.id;
        self.registered = Some((id, fingerprint));
        report_video_prompt_progress(
            &mut self.progress,
            10,
            100,
            "已准备插入片段前后项和视觉锚点",
        )?;
        Ok(id)
    }

    async fn model(
        &mut self,
        call: PreparedVideoModelCall,
        validator: &mut dyn VideoModelValidator,
    ) -> Result<PreparedVideoPromptGenerationTrace, AppError> {
        if self.cancel_token.is_cancelled() {
            return Err(AppError::Cancelled);
        }
        let (workflow_run_id, fingerprint) = self
            .registered
            .as_ref()
            .ok_or_else(|| AppError::ConfigError("插入片段工作流尚未登记".into()))?;
        if call.prompt_name != INSERTED_SEGMENT_PROMPT_NAME
            || call.call_key != INSERTED_SEGMENT_CHECKPOINT_KEY
            || &call.fingerprint != fingerprint
        {
            return Err(AppError::Forbidden(
                "插入片段模型请求与当前工作流不匹配".into(),
            ));
        }
        render_or_restore_prepared_worker_model(
            WorkerModelExecution {
                service: self.service,
                workflow_run_id: *workflow_run_id,
                project_id: self.project_id,
                prompt_renderer: self.prompt_renderer,
                cancel_token: Some(self.cancel_token),
                step: VideoPromptStepProgress::new(20, 100, "正在生成插入片段描述"),
                progress: &mut self.progress,
                chunks: &mut self.chunks,
                structured_progress: None,
            },
            call,
            validator,
        )
        .await
    }
}
