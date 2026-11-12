use crate::{
    AppState,
    actions::app_error_message,
    sidecar_clients::{ModelDiscoveryKind, discover_models},
};
use a4n_api_contract::config::ModelDiscoveryInput;
use a4n_model_discovery_contract::ModelDiscoveryRequest;
use a4n_model_discovery_contract::ModelDiscoveryResult;

pub async fn detect_llm_config_models(
    state: &AppState,
    user_id: i64,
    input: ModelDiscoveryInput,
) -> Result<ModelDiscoveryResult, String> {
    detect_config_models(state, user_id, ModelDiscoveryKind::Llm, input).await
}

pub async fn detect_image_config_models(
    state: &AppState,
    user_id: i64,
    input: ModelDiscoveryInput,
) -> Result<ModelDiscoveryResult, String> {
    detect_config_models(state, user_id, ModelDiscoveryKind::Image, input).await
}

pub async fn detect_video_config_models(
    state: &AppState,
    user_id: i64,
    input: ModelDiscoveryInput,
) -> Result<ModelDiscoveryResult, String> {
    detect_config_models(state, user_id, ModelDiscoveryKind::Video, input).await
}

async fn detect_config_models(
    state: &AppState,
    user_id: i64,
    kind: ModelDiscoveryKind,
    input: ModelDiscoveryInput,
) -> Result<ModelDiscoveryResult, String> {
    let connection = state
        .config_read_application()
        .discovery_connection(user_id, input)
        .await
        .map_err(app_error_message)?;
    let modality = match kind {
        ModelDiscoveryKind::Llm => a4n_domain::provider_access::ModelModality::Llm,
        ModelDiscoveryKind::Image => a4n_domain::provider_access::ModelModality::Image,
        ModelDiscoveryKind::Video => a4n_domain::provider_access::ModelModality::Video,
    };
    connection.identity.validate_for(modality)?;
    let request = ModelDiscoveryRequest {
        identity: connection.identity,
        base_url: connection.base_url,
        api_key: connection.api_key,
    };
    discover_models(
        state.runtime_profile(),
        state.capabilities().llm.clone(),
        state.capabilities().image.clone(),
        state.capabilities().video.clone(),
        kind,
        request,
    )
    .await
}
