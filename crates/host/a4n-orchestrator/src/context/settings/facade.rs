//! Generation-time configuration reads; user mutations belong to Config Worker.

use super::*;

impl OrchestratorContext {
    pub(crate) async fn save_video_execution(
        &self,
        video_id: i64,
        config: &VideoProviderConfig,
    ) -> Result<(), AppError> {
        self.settings.save_video_execution(video_id, config).await
    }
    pub(crate) async fn restore_video_execution(
        &self,
        video_id: i64,
    ) -> Result<VideoProviderConfig, AppError> {
        self.settings.restore_video_execution(video_id).await
    }

    pub(crate) async fn active_generated_video_ids_for_config(
        &self,
        config: &VideoProviderConfig,
    ) -> Result<Vec<i64>, AppError> {
        self.settings
            .active_generated_video_ids_for_config(config)
            .await
    }
}
