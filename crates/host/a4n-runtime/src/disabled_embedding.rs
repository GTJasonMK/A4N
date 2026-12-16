use a4n_domain::ProviderError;
use a4n_embedding_provider_contract::{
    EmbeddingBackend, EmbeddingModelIdentity, EmbeddingProvider,
};
use async_trait::async_trait;

pub(crate) struct DisabledEmbeddingProvider {
    dimension: usize,
    batch_size: usize,
}

impl DisabledEmbeddingProvider {
    pub(crate) fn new(dimension: usize, batch_size: usize) -> Self {
        Self {
            dimension,
            batch_size,
        }
    }

    fn error(&self) -> ProviderError {
        ProviderError::Configuration("Embedding 能力未安装或未启用".into())
    }
}

#[async_trait]
impl EmbeddingProvider for DisabledEmbeddingProvider {
    async fn embed(&self, _texts: Vec<String>) -> Result<Vec<Vec<f32>>, ProviderError> {
        Err(self.error())
    }
    fn dimension(&self) -> usize {
        self.dimension
    }
    fn model_name(&self) -> &str {
        "disabled-embedding"
    }
    fn backend(&self) -> EmbeddingBackend {
        EmbeddingBackend::Dynamic
    }
    fn batch_size(&self) -> usize {
        self.batch_size
    }
    async fn model_identity(&self) -> Result<EmbeddingModelIdentity, ProviderError> {
        Err(self.error())
    }
}
