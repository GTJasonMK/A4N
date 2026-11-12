//! Generation-time configuration reads; user mutations belong to Config Worker.

use super::*;

impl ConfigApplication {
    pub(in crate::context) async fn start_model_usage_record(
        &self,
        input: ModelUsageRecordStart,
    ) -> Result<i64, AppError> {
        a4n_db::model_usage::start_model_usage_record_id(self.database.executor(), input).await
    }

    pub(in crate::context) async fn finish_model_usage_record(
        &self,
        record_id: i64,
        input: ModelUsageRecordCompletion,
    ) -> Result<(), AppError> {
        a4n_db::model_usage::finish_model_usage_record(self.database.executor(), record_id, input)
            .await
    }

    pub(in crate::context) async fn resolve_llm_config(
        &self,
        caller_user_id: i64,
        config_id: Option<i64>,
    ) -> Result<a4n_provider_contract::LlmProviderConfig, AppError> {
        a4n_config_read_core::provider_access::resolve_llm_config(
            self.database.executor(),
            a4n_config_read_core::provider_access::ConfigurationCaller::User(caller_user_id),
            config_id,
        )
        .await
    }

    pub(in crate::context) async fn resolve_image_provider(
        &self,
        caller_user_id: i64,
        config_id: Option<i64>,
    ) -> Result<a4n_provider_contract::ImageProviderConfig, AppError> {
        a4n_config_read_core::provider_access::resolve_image_config(
            self.database.executor(),
            a4n_config_read_core::provider_access::ConfigurationCaller::User(caller_user_id),
            config_id,
        )
        .await
    }

    pub(in crate::context) async fn resolve_video_provider(
        &self,
        caller_user_id: i64,
        config_id: Option<i64>,
    ) -> Result<a4n_provider_contract::VideoProviderConfig, AppError> {
        a4n_config_read_core::provider_access::resolve_video_config(
            self.database.executor(),
            a4n_config_read_core::provider_access::ConfigurationCaller::User(caller_user_id),
            config_id,
        )
        .await
    }

    pub(crate) async fn save_video_execution(
        &self,
        video_id: i64,
        config: &VideoProviderConfig,
    ) -> Result<(), AppError> {
        a4n_config_read_core::provider_access::admit_video_execution(
            self.database.executor(),
            video_id,
            config,
        )
        .await
    }

    pub(crate) async fn restore_video_execution(
        &self,
        video_id: i64,
    ) -> Result<VideoProviderConfig, AppError> {
        a4n_config_read_core::provider_access::restore_video_execution(
            self.database.executor(),
            video_id,
        )
        .await
    }

    pub(in crate::context) async fn video_execution_for_job(
        &self,
        project_id: Option<i64>,
        job_id: &str,
    ) -> Result<VideoProviderConfig, AppError> {
        let id = a4n_db::config::provider_access::video_execution_id_for_job(
            self.database.executor(),
            project_id,
            job_id,
        )
        .await?;
        self.restore_video_execution(id).await
    }

    pub(in crate::context) async fn active_generated_video_ids_for_config(
        &self,
        config: &VideoProviderConfig,
    ) -> Result<Vec<i64>, AppError> {
        a4n_db::config::provider_access::active_video_execution_ids(
            self.database.executor(),
            config.id,
            config.identity.owner_user_id,
            config
                .identity
                .connection_id
                .ok_or_else(|| AppError::ConfigError("视频配置缺少连接身份".into()))?,
        )
        .await
    }

    pub(in crate::context) async fn default_embedding_config_optional(
        &self,
        caller_user_id: i64,
    ) -> Result<Option<a4n_provider_contract::EmbeddingProviderConfig>, AppError> {
        a4n_config_read_core::provider_access::default_embedding_config_optional(
            self.database.executor(),
            a4n_config_read_core::provider_access::ConfigurationCaller::User(caller_user_id),
        )
        .await
    }

    pub(in crate::context) async fn default_embedding_config(
        &self,
        caller_user_id: i64,
    ) -> Result<a4n_provider_contract::EmbeddingProviderConfig, AppError> {
        a4n_config_read_core::provider_access::resolve_embedding_config(
            self.database.executor(),
            a4n_config_read_core::provider_access::ConfigurationCaller::User(caller_user_id),
            None,
        )
        .await
    }
}
