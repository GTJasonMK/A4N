use crate::AppState;
use a4n_provider_contract::ImageProviderConfig;

pub(crate) async fn resolve_image_config(
    state: &AppState,
    config_id: Option<i64>,
) -> Result<ImageProviderConfig, String> {
    resolve_image_provider_config(state, config_id).await
}

pub(crate) async fn resolve_image_provider_config(
    state: &AppState,
    config_id: Option<i64>,
) -> Result<ImageProviderConfig, String> {
    state
        .provider_runtime()
        .resolve_image_config(config_id)
        .await
        .map_err(crate::actions::app_error_message)
}
