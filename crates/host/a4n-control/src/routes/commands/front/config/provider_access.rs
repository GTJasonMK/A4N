use super::shared::config_web_input_command;
use crate::routes::commands::config_records_actions;
use a4n_api_contract::provider_catalog::{
    CreateProviderConnection, DeleteModelProvider, DeleteProviderConnection,
    ListProviderConnectionsInput, ModelProvider, SelectSystemModelInput, UpdateProviderConnection,
};

config_web_input_command!(
    admin_create_model_provider,
    ModelProvider,
    config_records_actions::create_model_provider
);
config_web_input_command!(
    admin_update_model_provider,
    ModelProvider,
    config_records_actions::update_model_provider
);
config_web_input_command!(
    admin_delete_model_provider,
    DeleteModelProvider,
    config_records_actions::delete_model_provider
);
config_web_input_command!(
    list_provider_connections,
    ListProviderConnectionsInput,
    config_records_actions::list_provider_connections
);
config_web_input_command!(
    create_provider_connection,
    CreateProviderConnection,
    config_records_actions::create_provider_connection
);
config_web_input_command!(
    update_provider_connection,
    UpdateProviderConnection,
    config_records_actions::update_provider_connection
);
config_web_input_command!(
    delete_provider_connection,
    DeleteProviderConnection,
    config_records_actions::delete_provider_connection
);
config_web_input_command!(
    select_system_model,
    SelectSystemModelInput,
    config_records_actions::select_system_model
);
config_web_input_command!(
    import_legacy_models,
    a4n_api_contract::config::LegacyModelImportInput,
    config_records_actions::import_legacy_models
);
