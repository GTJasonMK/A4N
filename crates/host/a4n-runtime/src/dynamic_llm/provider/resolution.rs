use std::sync::Arc;

use crate::provider_runtime::DynamicProviderFacade;
use a4n_error::AppError;
use a4n_llm_client::LlmClient;
use a4n_llm_provider_contract::provider::ModelCapabilities;
use a4n_provider_contract::LlmProviderConfig;

use super::super::contracts::{DynamicLlmProvider, ResolvedLlmModel};

impl DynamicLlmProvider {
    pub(crate) async fn resolve_llm_config(
        &self,
        config_id: Option<i64>,
    ) -> Result<LlmProviderConfig, AppError> {
        self.resolve_model_by_id(config_id).await
    }

    pub(crate) async fn agent_protocol_for_config_id(
        &self,
        config_id: Option<i64>,
    ) -> Result<String, AppError> {
        let model = self.resolve_model_by_id(config_id).await?;
        if !a4n_domain::agent::valid_agent_protocol(&model.agent_protocol) {
            return Err(AppError::ConfigError(format!(
                "LLM 配置 {} 使用不支持的 agent_protocol: {}",
                model.name, model.agent_protocol
            )));
        }
        Ok(model.agent_protocol)
    }

    pub(crate) async fn capabilities_for_config_id(
        &self,
        config_id: Option<i64>,
    ) -> Result<ModelCapabilities, AppError> {
        let model = self.resolve_model_by_id(config_id).await?;
        super::super::config::model_capabilities(&model)
    }

    /// 使用动态 provider 窄 facade 构造（不持有完整编排上下文）。
    pub(crate) fn new(facade: DynamicProviderFacade) -> Self {
        Self {
            facade,
            sidecar_client: None,
        }
    }

    pub(crate) fn new_with_sidecar_client(
        facade: DynamicProviderFacade,
        sidecar_client: Arc<dyn LlmClient>,
    ) -> Self {
        Self {
            facade,
            sidecar_client: Some(sidecar_client),
        }
    }

    pub(super) async fn resolve_model_by_id(
        &self,
        config_id: Option<i64>,
    ) -> Result<LlmProviderConfig, AppError> {
        self.facade.resolve_llm_config(config_id).await
    }

    pub(in crate::dynamic_llm) async fn resolve_runtime_model_by_id(
        &self,
        config_id: Option<i64>,
    ) -> Result<ResolvedLlmModel, AppError> {
        let model = self.resolve_model_by_id(config_id).await?;
        ResolvedLlmModel::new(model)
    }
}
