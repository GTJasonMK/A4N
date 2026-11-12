//! Provider ports still required by generation workflows.

use super::*;

#[async_trait::async_trait]
impl VideoProviderConfigPort for OrchestratorContext {
    async fn for_provider_job(
        &self,
        project_id: Option<i64>,
        provider_kind: &str,
        provider_job_id: &str,
    ) -> Result<VideoProviderConfig, AppError> {
        self.resolve_video_config_for_provider_job(project_id, provider_kind, provider_job_id)
            .await
    }
}
