use crate::AppState;
use a4n_api_contract::config::{ImageConfigInput, ImageConfigSummary, UpdateImageConfigInput};
use a4n_error::AppError;

pub async fn list_image_configs(
    state: &AppState,
    caller_user_id: i64,
    scope: ConfigScope,
) -> Result<Vec<ImageConfigSummary>, String> {
    state
        .config_read_application()
        .list_image(caller_user_id, scope)
        .await
        .map_err(|error| error.to_string())
}

pub async fn add_image_config(
    state: &AppState,
    caller_user_id: i64,
    input: ImageConfigInput,
) -> Result<ImageConfigSummary, AppError> {
    state
        .config_mutation_application()
        .create_image(caller_user_id, input)
        .await
}

pub async fn update_image_config(
    state: &AppState,
    caller_user_id: i64,
    config_id: i64,
    input: UpdateImageConfigInput,
) -> Result<ImageConfigSummary, AppError> {
    state
        .config_mutation_application()
        .update_image(caller_user_id, config_id, input)
        .await
}

pub async fn remove_image_config(
    state: &AppState,
    caller_user_id: i64,
    config_id: i64,
    scope: ConfigScope,
) -> Result<(), AppError> {
    state
        .config_mutation_application()
        .delete_image(caller_user_id, config_id, scope)
        .await
}

pub async fn set_default_image_config(
    state: &AppState,
    caller_user_id: i64,
    config_id: i64,
    scope: ConfigScope,
) -> Result<(), AppError> {
    state
        .config_mutation_application()
        .set_default_image(caller_user_id, config_id, scope)
        .await
}
use a4n_api_contract::provider_catalog::ConfigScope;
