use std::sync::Arc;

use a4n_api_contract::manga::{
    MangaPipelineArtifactStage, MangaPipelineGenerationHost, MangaPipelinePreviewApplicationPort,
    MangaPipelinePreviewStep, MangaPipelineReadApplicationPort, MangaPipelineRunInput,
    MangaPipelineStopAfter, MangaPipelineWorkerPort, MangaPromptOptimizationHost,
    MangaRecordApplicationPort, OptimizeMangaPromptInput,
};
use a4n_api_contract::prompt::PromptRenderPort;
use a4n_error::AppError;
use a4n_manga_record_worker_contract::{
    BindMangaReferenceImageInput, DeleteMangaPageInput, DeleteMangaPipelineArtifactInput,
    DeleteMangaPromptInput, MANGA_ARTIFACT_LIST_OPERATION, MANGA_ARTIFACT_SAVE_OPERATION,
    MANGA_DELETION_PREVIEW_OPERATION, MANGA_PAGE_IMAGE_PREPARE_OPERATION,
    MANGA_PAGE_IMAGE_PUBLISH_OPERATION, MANGA_PIPELINE_BEGIN_WORKFLOW_OPERATION,
    MANGA_PIPELINE_SOURCE_OPERATION, MANGA_PIPELINE_STATUS_OPERATION,
    MANGA_PIPELINE_STATUSES_OPERATION, MANGA_PROMPT_UPDATE_OPERATION,
    MANGA_RECORD_DELETE_OPERATION, MANGA_RECORD_LIST_OPERATION, MANGA_RECORD_WORKER_ID,
    MANGA_REFERENCE_BIND_OPERATION, MANGA_REFERENCE_PREPARE_OPERATION,
    MANGA_REFERENCE_PUBLISH_OPERATION, MANGA_SOURCE_PREPARE_OPERATION, MangaChapterInput,
    MangaInspectionKind, MangaPageImageInput, MangaPageImagePlan, MangaPagePromptSummary,
    MangaPipelineArtifactDeletionPreview, MangaPipelineArtifactRecord, MangaPipelineInspection,
    MangaPipelineRequest, MangaPipelineResult, MangaPipelineSource, MangaPipelineSourceInput,
    MangaPipelineStatusSummary, MangaPipelineStatusesInput, MangaPipelineWorkflowInput,
    MangaRecordDeletion, MangaRecordDeletionAck, MangaReferenceImageInput, MangaReferenceImagePlan,
    MangaStandaloneSourceSummary, PrepareStandaloneComicSourceInput,
    PreviewMangaPipelineArtifactDeletionInput, PublishMangaPageImageInput,
    PublishMangaReferenceImageInput, SaveMangaPipelineArtifactInput, UpdateMangaPromptInput,
};
use async_trait::async_trait;

use super::WorkerRpcClient;

mod pipeline;

#[derive(Clone, Debug)]
pub(crate) struct MangaRpcClient {
    rpc: WorkerRpcClient,
}

impl MangaRpcClient {
    pub(crate) fn from_registry(registry: Arc<a4n_runtime::PackageWorkerRegistry>) -> Self {
        Self {
            rpc: WorkerRpcClient::from_registry(MANGA_RECORD_WORKER_ID, registry),
        }
    }

    async fn delete(
        &self,
        user_id: i64,
        project_id: Option<i64>,
        deletion: MangaRecordDeletion,
    ) -> Result<(), AppError> {
        let _: MangaRecordDeletionAck = self
            .rpc
            .command(user_id, project_id, MANGA_RECORD_DELETE_OPERATION, deletion)
            .await?;
        Ok(())
    }
}

#[async_trait]
impl MangaPipelinePreviewApplicationPort for MangaRpcClient {
    async fn preflight(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_number: i32,
        page_number: Option<u32>,
        stop_after: Option<MangaPipelineStopAfter>,
        run_stage: Option<MangaPipelineArtifactStage>,
        prompt_renderer: &dyn PromptRenderPort,
    ) -> Result<(), AppError> {
        match self
            .pipeline_request(
                user_id,
                MangaPipelineRequest::Inspect(MangaPipelineInspection {
                    project_id,
                    chapter_number,
                    page_number,
                    stop_after,
                    run_stage,
                    kind: MangaInspectionKind::Preflight,
                }),
                prompt_renderer,
                None,
            )
            .await?
        {
            MangaPipelineResult::PreflightAccepted => Ok(()),
            _ => Err(AppError::ConfigError(
                "漫画 Worker 返回了错误的请求检查类型".into(),
            )),
        }
    }

    async fn preview(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_number: i32,
        page_number: Option<u32>,
        resume_from_checkpoint: bool,
        stop_after: Option<MangaPipelineStopAfter>,
        run_stage: Option<MangaPipelineArtifactStage>,
        prompt_renderer: &dyn PromptRenderPort,
    ) -> Result<Vec<MangaPipelinePreviewStep>, AppError> {
        match self
            .pipeline_request(
                user_id,
                MangaPipelineRequest::Inspect(MangaPipelineInspection {
                    project_id,
                    chapter_number,
                    page_number,
                    stop_after,
                    run_stage,
                    kind: MangaInspectionKind::Preview {
                        resume_from_checkpoint,
                    },
                }),
                prompt_renderer,
                None,
            )
            .await?
        {
            MangaPipelineResult::Preview(steps) => Ok(steps),
            _ => Err(AppError::ConfigError(
                "漫画 Worker 返回了错误的请求检查类型".into(),
            )),
        }
    }
}

#[async_trait]
impl MangaPipelineWorkerPort for MangaRpcClient {
    async fn prepare_source(
        &self,
        user_id: i64,
        input: MangaPipelineSourceInput,
    ) -> Result<MangaPipelineSource, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                MANGA_PIPELINE_SOURCE_OPERATION,
                input,
            )
            .await
    }

    async fn begin_workflow(
        &self,
        user_id: i64,
        input: MangaPipelineWorkflowInput,
    ) -> Result<i64, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                MANGA_PIPELINE_BEGIN_WORKFLOW_OPERATION,
                input,
            )
            .await
    }

    async fn generate(
        &self,
        user_id: i64,
        input: MangaPipelineRunInput,
        renderer: &dyn PromptRenderPort,
        host: &dyn MangaPipelineGenerationHost,
    ) -> Result<Vec<(i64, i32, Option<i64>)>, AppError> {
        match self
            .pipeline_request(
                user_id,
                MangaPipelineRequest::Run(input),
                renderer,
                Some(host),
            )
            .await?
        {
            MangaPipelineResult::Generated(rows) => Ok(rows),
            _ => Err(AppError::ConfigError(
                "漫画 Worker 返回了错误的生成结果类型".into(),
            )),
        }
    }
}

#[async_trait]
impl MangaRecordApplicationPort for MangaRpcClient {
    async fn prepare_page_image(
        &self,
        user_id: i64,
        input: MangaPageImageInput,
    ) -> Result<MangaPageImagePlan, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                MANGA_PAGE_IMAGE_PREPARE_OPERATION,
                input,
            )
            .await
    }

    async fn publish_page_image(
        &self,
        user_id: i64,
        input: PublishMangaPageImageInput,
    ) -> Result<(), AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                MANGA_PAGE_IMAGE_PUBLISH_OPERATION,
                input,
            )
            .await
    }

    async fn prepare_reference_image(
        &self,
        user_id: i64,
        input: MangaReferenceImageInput,
    ) -> Result<MangaReferenceImagePlan, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                MANGA_REFERENCE_PREPARE_OPERATION,
                input,
            )
            .await
    }

    async fn publish_reference_image(
        &self,
        user_id: i64,
        input: PublishMangaReferenceImageInput,
    ) -> Result<(), AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.request.project_id),
                MANGA_REFERENCE_PUBLISH_OPERATION,
                input,
            )
            .await
    }

    async fn optimize_prompt(
        &self,
        user_id: i64,
        input: OptimizeMangaPromptInput,
        host: &dyn MangaPromptOptimizationHost,
    ) -> Result<MangaPagePromptSummary, AppError> {
        self.optimize_record_prompt(user_id, input, host).await
    }

    async fn save_artifact(
        &self,
        user_id: i64,
        input: SaveMangaPipelineArtifactInput,
    ) -> Result<MangaPipelineArtifactRecord, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                MANGA_ARTIFACT_SAVE_OPERATION,
                input,
            )
            .await
    }

    async fn update_prompt(
        &self,
        user_id: i64,
        input: UpdateMangaPromptInput,
    ) -> Result<MangaPagePromptSummary, AppError> {
        self.rpc
            .command(user_id, None, MANGA_PROMPT_UPDATE_OPERATION, input)
            .await
    }

    async fn prepare_standalone_source(
        &self,
        user_id: i64,
        input: PrepareStandaloneComicSourceInput,
    ) -> Result<MangaStandaloneSourceSummary, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                MANGA_SOURCE_PREPARE_OPERATION,
                input,
            )
            .await
    }

    async fn list_page_prompts(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<Vec<MangaPagePromptSummary>, AppError> {
        self.rpc
            .command(
                user_id,
                Some(project_id),
                MANGA_RECORD_LIST_OPERATION,
                MangaChapterInput {
                    project_id,
                    chapter_id,
                },
            )
            .await
    }

    async fn list_artifacts(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<Vec<MangaPipelineArtifactRecord>, AppError> {
        self.rpc
            .command(
                user_id,
                Some(project_id),
                MANGA_ARTIFACT_LIST_OPERATION,
                MangaChapterInput {
                    project_id,
                    chapter_id,
                },
            )
            .await
    }

    async fn preview_artifact_deletion(
        &self,
        user_id: i64,
        input: PreviewMangaPipelineArtifactDeletionInput,
    ) -> Result<MangaPipelineArtifactDeletionPreview, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                MANGA_DELETION_PREVIEW_OPERATION,
                input,
            )
            .await
    }

    async fn delete_artifact(
        &self,
        user_id: i64,
        input: DeleteMangaPipelineArtifactInput,
    ) -> Result<(), AppError> {
        self.delete(
            user_id,
            Some(input.project_id),
            MangaRecordDeletion::Artifact(input),
        )
        .await
    }

    async fn delete_page(&self, user_id: i64, input: DeleteMangaPageInput) -> Result<(), AppError> {
        self.delete(
            user_id,
            Some(input.project_id),
            MangaRecordDeletion::Page(input),
        )
        .await
    }

    async fn bind_reference_image(
        &self,
        user_id: i64,
        input: BindMangaReferenceImageInput,
    ) -> Result<MangaPagePromptSummary, AppError> {
        self.rpc
            .command(user_id, None, MANGA_REFERENCE_BIND_OPERATION, input)
            .await
    }

    async fn delete_by_chapter(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<(), AppError> {
        self.delete(
            user_id,
            Some(project_id),
            MangaRecordDeletion::Chapter(MangaChapterInput {
                project_id,
                chapter_id,
            }),
        )
        .await
    }

    async fn delete_prompt(
        &self,
        user_id: i64,
        input: DeleteMangaPromptInput,
    ) -> Result<(), AppError> {
        self.delete(user_id, None, MangaRecordDeletion::Prompt(input))
            .await
    }
}

#[async_trait]
impl MangaPipelineReadApplicationPort for MangaRpcClient {
    async fn status(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<MangaPipelineStatusSummary, AppError> {
        self.rpc
            .command(
                user_id,
                Some(project_id),
                MANGA_PIPELINE_STATUS_OPERATION,
                MangaChapterInput {
                    project_id,
                    chapter_id,
                },
            )
            .await
    }

    async fn statuses(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_ids: Vec<i64>,
    ) -> Result<Vec<MangaPipelineStatusSummary>, AppError> {
        self.rpc
            .command(
                user_id,
                Some(project_id),
                MANGA_PIPELINE_STATUSES_OPERATION,
                MangaPipelineStatusesInput {
                    project_id,
                    chapter_ids,
                },
            )
            .await
    }
}
