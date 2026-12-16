//! 图片生成的应用端口和工作流生命周期。

mod image;

pub(crate) use a4n_image_host_contract::{
    GalgameImageGenerationApplicationPort, ImageBatchRequestPreviewApplicationPort,
    ImageCanvasRequestPreviewApplicationPort, ImageGenerationHostPort, ImageGenerationProgress,
    ImageGenerationTaskApplicationPort, ImageObjectProfileRequestPreviewApplicationPort,
    ImagePageRequestPreviewApplicationPort, ImageSceneRequestPreviewApplicationPort,
    PersistGeneratedImageFileInput, PrepareGeneratedImageFileInput, PreparedImageGenerationRequest,
};
#[cfg(test)]
pub(crate) use a4n_image_host_contract::{PersistedGeneratedImageFile, PreparedGeneratedImageFile};
pub(crate) use image::batch::application::{
    BatchImageExecutionItem, BatchImageGenerationApplicationInput, BatchImageGenerationOutcome,
};
pub(crate) use image::generation::generated_image_record_summary;
pub(crate) use image::generation::{
    ImageGenerationExecutionInput, ImageGenerationPostCommitAction, ImageGenerationWorkflowBinding,
    image_generation_request_trace_json,
};

pub(crate) use image::workflow::{
    batch_image_item_step_key, batch_image_workflow_run_input, image_generation_step_key,
    image_generation_workflow_fingerprint, image_generation_workflow_run_input,
};

#[cfg(test)]
pub(crate) use a4n_domain::media::{
    MEDIA_BINDING_ROLE_BACKGROUND, MEDIA_BINDING_ROLES, MEDIA_BINDING_TARGET_KINDS,
    MEDIA_KIND_AUDIO, MEDIA_KIND_VIDEO, MEDIA_ORIGIN_ASSEMBLED_PREVIEW,
    MEDIA_ORIGIN_EXTRACTED_FRAME, MEDIA_ORIGIN_IMPORTED, MEDIA_STATUS_CANCELLED,
    MEDIA_STATUS_FAILED, MEDIA_STATUS_PENDING, MEDIA_STATUS_RUNNING,
};
pub(crate) use a4n_domain::media::{
    MEDIA_STATUS_COMPLETED, galgame_media_binding_required_media_kind,
    is_valid_galgame_media_binding_pair, is_valid_media_binding_role,
    is_valid_media_binding_target_kind, is_valid_media_kind, is_valid_media_origin,
    is_valid_media_status,
};

use a4n_error::AppError;

use crate::OrchestratorContext;

impl OrchestratorContext {
    /// 单张图片生成：校验后创建/恢复 workflow_run，并返回 step_key 与指纹。
    pub(crate) async fn begin_image_generation_workflow_validated(
        &self,
        project_id: i64,
        chapter_id: Option<i64>,
        command: &str,
        image_type: &str,
        panel_id: Option<&str>,
        request_json: &serde_json::Value,
        metadata_json: Option<&serde_json::Value>,
        reuse_completed: bool,
    ) -> Result<ImageGenerationWorkflowStart, AppError> {
        let (input, step_key, fingerprint_json) = image_generation_workflow_run_input(
            project_id,
            chapter_id,
            command,
            image_type,
            panel_id,
            request_json,
            metadata_json,
        )
        .map_err(AppError::InvalidArgument)?;
        let workflow_run = if reuse_completed
            && let Some(run) = self
                .latest_workflow_run_by_business_key(&input.business_key)
                .await?
            && run.status == a4n_domain::workflow::WORKFLOW_STATUS_COMPLETED
        {
            run
        } else {
            self.begin_or_resume_workflow_run_validated(input).await?
        };
        Ok(ImageGenerationWorkflowStart {
            workflow_run,
            step_key,
            fingerprint_json,
        })
    }
}

/// 单张图片生成 begin 的返回值（workflow + Host 后续 checkpoint 所需字段）。
#[derive(Debug, Clone)]
pub struct ImageGenerationWorkflowStart {
    pub workflow_run: a4n_domain::workflow::WorkflowRunSummary,
    pub step_key: String,
    pub fingerprint_json: serde_json::Value,
}
