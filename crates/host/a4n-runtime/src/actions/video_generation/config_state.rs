use crate::AppState;
use a4n_provider_contract::VideoProviderConfig;

pub(in crate::actions) async fn resolve_video_config(
    state: &AppState,
    config_id: Option<i64>,
) -> Result<VideoProviderConfig, String> {
    state
        .provider_runtime()
        .resolve_video_config(config_id)
        .await
        .map_err(crate::actions::app_error_message)
}
