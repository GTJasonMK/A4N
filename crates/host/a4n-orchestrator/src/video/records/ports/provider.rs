//! provider 执行 port。

use super::*;
use async_trait::async_trait;

#[async_trait]
impl VideoProviderExecutionApplicationPort for crate::OrchestratorContext {
    async fn poll_provider_job(
        &self,
        user_id: i64,
        video_id: i64,
        host_port: &dyn VideoProviderHostPort,
    ) -> Result<GeneratedVideoSummary, AppError> {
        let video = self.required_video_record(video_id).await?;
        self.verify_project_permission(
            video.project_id,
            user_id,
            a4n_domain::collaboration::ProjectAccessRole::Editor,
        )
        .await?;
        if !crate::video::has_active_provider_job(video.provider_job_id.as_deref(), &video.status) {
            return Ok(generated_video_summary(&video));
        }
        let config = self.restore_video_execution(video_id).await?;
        config
            .identity
            .validate_caller(Some(user_id))
            .map_err(AppError::Forbidden)?;
        let prompt_id = a4n_domain::video::generated_video_prompt_id(video.metadata_json.as_ref());
        let updated = self
            .poll_video_provider_once_validated(
                video,
                &config,
                prompt_id,
                CancellationToken::new(),
                host_port,
            )
            .await?;
        Ok(generated_video_summary(&updated))
    }
}
