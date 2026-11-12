#[async_trait::async_trait]
impl ConfigReadApplicationPort for ConfigReadWorkerClient {
    async fn provider_catalog(&self, caller_user_id: i64) -> Result<ModelProviderCatalog, AppError> {
        self.user_command(caller_user_id, CONFIG_PROVIDER_CATALOG_OPERATION, EmptyInput {}).await
    }
    async fn provider_connections(&self, caller_user_id: i64, scope: ConfigScope) -> Result<Vec<ProviderConnectionSummary>, AppError> {
        self.user_command(caller_user_id, CONFIG_CONNECTION_LIST_OPERATION, ConnectionListInput { scope }).await
    }
    async fn llm_configs_exist(&self) -> Result<bool, AppError> {
        self.command(Self::service(), CONFIG_READ_LLM_EXISTS_OPERATION, EmptyInput {}).await
    }
    async fn image_configs_exist(&self) -> Result<bool, AppError> {
        self.command(Self::service(), CONFIG_READ_IMAGE_EXISTS_OPERATION, EmptyInput {}).await
    }
    async fn video_configs_exist(&self) -> Result<bool, AppError> {
        self.command(Self::service(), CONFIG_READ_VIDEO_EXISTS_OPERATION, EmptyInput {}).await
    }
    async fn discovery_connection(&self, caller_user_id: i64, input: ModelDiscoveryInput) -> Result<a4n_provider_contract::ProviderConnectionConfig, AppError> {
        self.user_command(caller_user_id, CONFIG_READ_DISCOVERY_CONNECTION_OPERATION, input).await
    }
    async fn llm_config_for_connectivity_test(&self, caller_user_id: i64, config_id: i64, scope: ConfigScope) -> Result<LlmProviderConfig, AppError> {
        self.user_command(caller_user_id, CONFIG_READ_LLM_CONNECTIVITY_OPERATION, ConfigIdInput { config_id, scope }).await
    }
    async fn embedding_config_for_connectivity_test(&self, caller_user_id: i64, config_id: i64, scope: ConfigScope) -> Result<EmbeddingProviderConfig, AppError> {
        self.user_command(caller_user_id, CONFIG_READ_EMBEDDING_CONNECTIVITY_OPERATION, ConfigIdInput { config_id, scope }).await
    }
    async fn image_config_for_connectivity_test(&self, caller_user_id: i64, config_id: i64, scope: ConfigScope) -> Result<ImageConfigForConnectivityTest, AppError> {
        self.user_command(caller_user_id, CONFIG_READ_IMAGE_CONNECTIVITY_OPERATION, ConfigIdInput { config_id, scope }).await
    }
    async fn list_llm(&self, caller_user_id: i64, scope: ConfigScope) -> Result<Vec<LlmConfigSummary>, AppError> {
        self.user_command(caller_user_id, CONFIG_READ_LLM_LIST_OPERATION, ConnectionListInput { scope }).await
    }
    async fn list_image(&self, caller_user_id: i64, scope: ConfigScope) -> Result<Vec<ImageConfigSummary>, AppError> {
        self.user_command(caller_user_id, CONFIG_READ_IMAGE_LIST_OPERATION, ConnectionListInput { scope }).await
    }
    async fn list_video(&self, caller_user_id: i64, scope: ConfigScope) -> Result<Vec<VideoConfigSummary>, AppError> {
        self.user_command(caller_user_id, CONFIG_READ_VIDEO_LIST_OPERATION, ConnectionListInput { scope }).await
    }
    async fn list_embedding(&self, caller_user_id: i64, scope: ConfigScope) -> Result<Vec<EmbeddingConfigSummary>, AppError> {
        self.user_command(caller_user_id, CONFIG_READ_EMBEDDING_LIST_OPERATION, ConnectionListInput { scope }).await
    }
}
