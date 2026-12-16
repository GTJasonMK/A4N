use std::sync::Arc;

use crate::provider_runtime::DynamicProviderFacade;
use a4n_config::app_config::AppConfig;
use a4n_embedding_client::EmbeddingClient;
use a4n_embedding_provider_contract::EmbeddingProvider;
use a4n_error::AppError;

use crate::{disabled_embedding::DisabledEmbeddingProvider, state::RuntimeProfile};

use super::SidecarEmbeddingProvider;

pub(crate) fn create_embedding_provider(
    facade: DynamicProviderFacade,
    config: &AppConfig,
    profile: RuntimeProfile,
    client: Option<Arc<dyn EmbeddingClient>>,
    local_client: Option<Arc<dyn EmbeddingClient>>,
) -> Result<Arc<dyn EmbeddingProvider>, AppError> {
    if profile.uses_sidecars()
        && let (Some(client), Some(local_client)) = (client, local_client)
    {
        return Ok(Arc::new(SidecarEmbeddingProvider::new(
            config.embedding.dimension,
            config.embedding.batch_size,
            facade,
            client,
            local_client,
        )));
    }
    #[cfg(feature = "embedded-embedding")]
    if !profile.uses_sidecars() {
        return Ok(Arc::new(
            crate::dynamic_embedding::DynamicEmbeddingProvider::new(
                facade,
                config.embedding.dimension,
                config.embedding.batch_size,
                config.embedding_models_dir(),
            ),
        ));
    }
    Ok(Arc::new(DisabledEmbeddingProvider::new(
        config.embedding.dimension,
        config.embedding.batch_size,
    )))
}
