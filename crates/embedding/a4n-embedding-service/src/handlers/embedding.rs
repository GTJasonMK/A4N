use a4n_domain::{ProviderError as AppError, embedding::EmbeddingBackendKind};
use a4n_embedding_contract::EmbedTextsPayload;
use a4n_embedding_provider_contract::EmbeddingProvider;
use a4n_embedding_providers::http::HttpEmbeddingProvider;
use a4n_embedding_providers::local::LocalEmbeddingProvider;

pub(crate) fn embedding_provider(
    payload: &EmbedTextsPayload,
) -> Result<Box<dyn EmbeddingProvider>, AppError> {
    a4n_embedding_sidecar::build_provider(payload, |backend, model| match backend {
        EmbeddingBackendKind::FastEmbed => Err(AppError::Configuration(
            "FastEmbed 请求由 embedding-local 服务处理".into(),
        )),
        EmbeddingBackendKind::LocalHash => {
            let expected_model = LocalEmbeddingProvider::new(payload.dimension);
            if model != expected_model.model_name() {
                return Err(AppError::Configuration(format!(
                    "local_hash embedding 模型必须是 {}，实际为 {model}",
                    expected_model.model_name()
                )));
            }
            Ok(Box::new(expected_model))
        }
        EmbeddingBackendKind::Api => Ok(Box::new(HttpEmbeddingProvider::new_with_batch(
            &payload.identity,
            required_api_base_url(payload)?,
            model,
            payload.dimension,
            payload.api_key.clone(),
            payload.batch_size,
        )?)),
    })
}

fn required_api_base_url(payload: &EmbedTextsPayload) -> Result<&str, AppError> {
    payload
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| AppError::Configuration("API embedding base_url 不能为空".to_string()))
}
