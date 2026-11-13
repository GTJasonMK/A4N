use super::super::contracts::LlmConfigSummary;
use crate::AppState;

pub async fn list_llm_config(
    state: &AppState,
    caller_user_id: i64,
    scope: ConfigScope,
) -> Result<Vec<LlmConfigSummary>, String> {
    state
        .config_read_application()
        .list_llm(caller_user_id, scope)
        .await
        .map_err(|error| error.to_string())
}
use a4n_api_contract::provider_catalog::ConfigScope;
