use crate::AppState;
use a4n_api_contract::provider_catalog::*;
use a4n_error::AppError;

pub async fn import_legacy_models(
    state: &AppState,
    caller_user_id: i64,
    input: a4n_api_contract::config::LegacyModelImportInput,
) -> Result<a4n_api_contract::config::LegacyModelImportReceipt, AppError> {
    state
        .config_mutation_application()
        .import_legacy_models(caller_user_id, input)
        .await
}

pub async fn select_system_model(
    state: &AppState,
    caller_user_id: i64,
    input: SelectSystemModelInput,
) -> Result<(), AppError> {
    state
        .config_mutation_application()
        .select_system_model(caller_user_id, input)
        .await
}

pub async fn model_provider_catalog(
    state: &AppState,
    caller_user_id: i64,
) -> Result<ModelProviderCatalog, AppError> {
    state
        .config_read_application()
        .provider_catalog(caller_user_id)
        .await
}

pub async fn list_provider_connections(
    state: &AppState,
    caller_user_id: i64,
    input: ListProviderConnectionsInput,
) -> Result<Vec<ProviderConnectionSummary>, AppError> {
    state
        .config_read_application()
        .provider_connections(caller_user_id, input.scope)
        .await
}

pub async fn create_model_provider(
    state: &AppState,
    caller_user_id: i64,
    input: ModelProvider,
) -> Result<ModelProvider, AppError> {
    state
        .config_mutation_application()
        .create_model_provider(caller_user_id, input)
        .await
}

pub async fn update_model_provider(
    state: &AppState,
    caller_user_id: i64,
    input: ModelProvider,
) -> Result<ModelProvider, AppError> {
    state
        .config_mutation_application()
        .update_model_provider(caller_user_id, input)
        .await
}

pub async fn delete_model_provider(
    state: &AppState,
    caller_user_id: i64,
    input: DeleteModelProvider,
) -> Result<(), AppError> {
    state
        .config_mutation_application()
        .delete_model_provider(caller_user_id, input)
        .await
}

pub async fn create_provider_connection(
    state: &AppState,
    caller_user_id: i64,
    input: CreateProviderConnection,
) -> Result<ProviderConnectionSummary, AppError> {
    state
        .config_mutation_application()
        .create_provider_connection(caller_user_id, input)
        .await
}

pub async fn update_provider_connection(
    state: &AppState,
    caller_user_id: i64,
    input: UpdateProviderConnection,
) -> Result<ProviderConnectionSummary, AppError> {
    state
        .config_mutation_application()
        .update_provider_connection(caller_user_id, input)
        .await
}

pub async fn delete_provider_connection(
    state: &AppState,
    caller_user_id: i64,
    input: DeleteProviderConnection,
) -> Result<(), AppError> {
    state
        .config_mutation_application()
        .delete_provider_connection(caller_user_id, input)
        .await
}
