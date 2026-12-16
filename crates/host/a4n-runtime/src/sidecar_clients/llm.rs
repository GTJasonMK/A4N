use std::sync::Arc;

use crate::provider_runtime::DynamicProviderFacade;
use a4n_error::AppError;
use a4n_llm_provider_contract::provider::LlmProvider;

use crate::sidecar_clients::RuntimeCapabilities;
use crate::state::RuntimeProfile;

pub(crate) fn create_llm_provider(
    facade: DynamicProviderFacade,
    profile: RuntimeProfile,
    capabilities: &RuntimeCapabilities,
) -> Result<Arc<dyn LlmProvider>, AppError> {
    if profile.uses_sidecars() {
        let client = capabilities.llm.clone().ok_or_else(|| {
            AppError::ConfigError("sidecar profile 缺少 LLM capability registry adapter".into())
        })?;
        return Ok(Arc::new(
            crate::dynamic_llm::DynamicLlmProvider::new_with_sidecar_client(facade, client),
        ));
    }

    Ok(Arc::new(crate::dynamic_llm::DynamicLlmProvider::new(
        facade,
    )))
}

#[cfg(test)]
pub(super) fn required_sidecar_client<T: Clone>(
    profile: RuntimeProfile,
    client: Option<&T>,
    capability: &str,
) -> Result<Option<T>, AppError> {
    if profile.uses_sidecars() {
        return client
            .cloned()
            .map(Some)
            .ok_or_else(|| AppError::ConfigError(missing_sidecar_capability_message(capability)));
    }
    Ok(None)
}

pub(super) fn missing_sidecar_capability_message(capability: &str) -> String {
    format!("{capability} sidecar capability 未配置，无法启用 sidecar profile")
}
