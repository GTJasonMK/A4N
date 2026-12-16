use super::*;

impl AppState {
    /// The Host drives this once after binding its listener, and supervises its error.
    pub async fn complete_host_startup(&self) -> Result<(), a4n_error::AppError> {
        self.host_startup_completed
            .get_or_try_init(|| async { self.recover_host().await })
            .await
            .map(|_| ())
    }

    async fn recover_host(&self) -> Result<(), a4n_error::AppError> {
        crate::actions::package::recover_package_lifecycles(self).await?;
        self.package_workers
            .ensure_host_running()
            .map_err(a4n_error::AppError::ConfigError)?;
        self.destructive_lifecycle()
            .continue_pending(self)
            .await
            .map_err(|current| a4n_error::AppError::InvalidState {
                current,
                operation: "恢复未完成 generation lifecycle operation".into(),
            })?;
        crate::actions::video_records::recover_expired_uploaded_video_sources(self.temp_dir());
        crate::actions::video_records::recover_expired_assembly_caches(self).await;
        crate::cleanup_outbox::recover_cleanup_outbox(self).await;
        crate::cleanup_outbox::spawn_cleanup_worker(self.clone());
        crate::actions::package::spawn_package_lifecycle_worker(self.clone());
        Ok(())
    }
}
