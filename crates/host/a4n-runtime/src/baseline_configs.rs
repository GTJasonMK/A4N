//! Empty-database baseline AI configs.
//!
//! Server-side public configs are seeded only when their table is empty. They
//! keep system credentials in versioned connections; account requests resolve
//! their own saved model selection.

mod env;
mod image;
mod llm;
mod video;

use a4n_api_contract::config::{ConfigMutationApplicationPort, ConfigReadApplicationPort};
use a4n_config::app_config::AppConfig;
use a4n_error::AppError;

fn bootstrap_binding(
    kind: a4n_domain::provider_access::ModelModality,
    backend: &str,
) -> Result<a4n_api_contract::provider_catalog::ModelConfigBinding, AppError> {
    use a4n_domain::provider_access::{ConfigScope, ModelConfigBinding, legacy_provider_service};
    let backend = backend.trim().to_ascii_lowercase();
    let (provider_id, service_id) =
        legacy_provider_service(kind, &backend).map_err(AppError::ConfigError)?;
    Ok(ModelConfigBinding {
        provider_id: provider_id.into(),
        service_id: service_id.into(),
        connection_id: None,
        scope: ConfigScope::System,
    })
}

pub async fn ensure_baseline_model_configs(
    config_read_application: &dyn ConfigReadApplicationPort,
    config_mutation_application: &dyn ConfigMutationApplicationPort,
    config: &AppConfig,
) -> Result<(), AppError> {
    config_mutation_application
        .insert_baseline_embedding_if_empty()
        .await?;
    llm::ensure_public_llm_config(
        config_read_application,
        config_mutation_application,
        &config.llm,
    )
    .await?;
    image::ensure_public_image_config(
        config_read_application,
        config_mutation_application,
        &config.image_gen,
    )
    .await?;
    video::ensure_public_video_config(config_read_application, config_mutation_application).await?;
    Ok(())
}
