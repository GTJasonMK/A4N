use a4n_api_contract::galgame::{
    GalgamePipelineCancellationApplicationPort, GalgamePipelineReadApplicationPort,
    GalgamePipelineStatusSummary, GalgameProgressReporter, StartGalgamePipelineInput,
};
use a4n_error::AppError;
use a4n_galgame_host_contract::pipeline::{
    GalgamePipelineExecutionApplicationPort, GalgamePipelineRecordsPort,
};

use crate::OrchestratorContext;

use super::{GalgameScriptDetail, application::GalgamePipelineApplicationInput};

#[async_trait::async_trait]
impl GalgamePipelineExecutionApplicationPort for OrchestratorContext {
    async fn start(
        &self,
        user_id: i64,
        input: StartGalgamePipelineInput,
        progress_reporter: Option<GalgameProgressReporter>,
        prompt_renderer: &dyn a4n_api_contract::prompt::PromptRenderPort,
        records: &dyn GalgamePipelineRecordsPort,
    ) -> Result<Option<GalgameScriptDetail>, AppError> {
        self.run_galgame_pipeline_for_user_validated(
            user_id,
            GalgamePipelineApplicationInput {
                request: input,
                progress_reporter,
                records,
            },
            prompt_renderer,
        )
        .await
    }
}

#[async_trait::async_trait]
impl GalgamePipelineReadApplicationPort for OrchestratorContext {
    async fn status(
        &self,
        user_id: i64,
        project_id: i64,
    ) -> Result<GalgamePipelineStatusSummary, AppError> {
        self.get_galgame_pipeline_status_for_user_validated(user_id, project_id)
            .await
    }
}

#[async_trait::async_trait]
impl GalgamePipelineCancellationApplicationPort for OrchestratorContext {
    async fn cancel(
        &self,
        user_id: i64,
        project_id: i64,
    ) -> Result<GalgamePipelineStatusSummary, AppError> {
        self.cancel_galgame_pipeline_for_user_validated(user_id, project_id)
            .await?;
        self.get_galgame_pipeline_status_for_user_validated(user_id, project_id)
            .await
    }
}
