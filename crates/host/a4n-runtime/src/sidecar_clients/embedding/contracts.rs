use a4n_api_contract::package::PackageId;
use a4n_domain::{embedding::embedding_provider_capabilities, provider_access::ModelAdapter};
pub(super) use a4n_embedding_contract::{
    EmbedTextsOutput, EmbedTextsPayload, EmbeddingModelPayload,
};
use a4n_embedding_provider_contract::{
    EMBEDDING_CONNECTIVITY_TEST_TEXT, validate_embedding_connectivity_vectors,
};
use a4n_error::AppError;
use a4n_provider_contract::EmbeddingProviderConfig;
use a4n_service_protocol::{
    EMBEDDING_CAPABILITY_VERSION, EMBEDDING_LOCAL_CAPABILITY_VERSION, ServiceRequest,
};

pub(super) use crate::dynamic_embedding::{positive_usize, required_text};

pub(crate) fn embedding_package(adapter: ModelAdapter) -> PackageId {
    if adapter == ModelAdapter::Fastembed {
        PackageId::EmbeddingLocal
    } else {
        PackageId::EmbeddingApi
    }
}

pub(super) fn embedding_request(
    payload: EmbedTextsPayload,
) -> Result<ServiceRequest<EmbedTextsPayload>, AppError> {
    use crate::sidecar_clients::{
        global_typed_provider_service_request, global_typed_service_request_without_secrets,
        service_app_error,
    };
    if embedding_package(payload.identity.adapter) == PackageId::EmbeddingLocal {
        global_typed_service_request_without_secrets(EMBEDDING_LOCAL_CAPABILITY_VERSION, payload)
    } else {
        global_typed_provider_service_request(EMBEDDING_CAPABILITY_VERSION, payload)
    }
    .map_err(service_app_error)
}

pub(super) fn embedding_connectivity_test_payload(
    model: &EmbeddingProviderConfig,
) -> Result<EmbedTextsPayload, AppError> {
    embedding_texts_payload(model, vec![EMBEDDING_CONNECTIVITY_TEST_TEXT.to_string()])
}

pub(super) fn embedding_texts_payload(
    model: &EmbeddingProviderConfig,
    texts: Vec<String>,
) -> Result<EmbedTextsPayload, AppError> {
    model
        .identity
        .validate_for(a4n_domain::provider_access::ModelModality::Embedding)
        .map_err(AppError::ConfigError)?;
    let backend =
        embedding_provider_capabilities(model.identity.adapter.backend_id()).ok_or_else(|| {
            AppError::ConfigError(format!(
                "embedding sidecar 不支持 backend={}",
                model.backend.trim()
            ))
        })?;
    Ok(EmbedTextsPayload {
        identity: model.identity.clone(),
        base_url: if backend.requires_base_url {
            Some(required_text(
                model.base_url.as_deref(),
                "Base URL",
                &model.name,
            )?)
        } else {
            None
        },
        api_key: if backend.accepts_api_key {
            model.api_key.clone()
        } else {
            None
        },
        model: required_text(Some(&model.model), "模型名", &model.name)?,
        dimension: positive_usize(model.dimension, "向量维度", &model.name)?,
        batch_size: positive_usize(model.batch_size, "批量大小", &model.name)?,
        texts,
    })
}

pub(super) fn validate_embedding_connectivity_output(
    output: &EmbedTextsOutput,
    expected_dimension: usize,
) -> Result<(), AppError> {
    if output.identity.dimension != expected_dimension {
        return Err(AppError::EmbeddingError(format!(
            "Embedding 连接测试身份维度不匹配：期望 {expected_dimension}，实际 {}",
            output.identity.dimension
        )));
    }
    validate_embedding_connectivity_vectors(&output.embeddings, expected_dimension)
        .map_err(AppError::from)
}

pub(super) fn embedding_model_payload(model: &str) -> EmbeddingModelPayload {
    EmbeddingModelPayload {
        model: model.to_string(),
    }
}

#[cfg(test)]
mod strict_output_tests {
    use super::*;

    #[test]
    fn embedding_output_rejects_unknown_fields() {
        let error = serde_json::from_value::<EmbedTextsOutput>(serde_json::json!({
            "identity": {"backend": "FastEmbed", "model": "model", "dimension": 2},
            "embeddings": [[0.0, 1.0]],
            "legacy_cache_dir": "/tmp/cache"
        }))
        .expect_err("embedding output must reject unknown fields");
        assert!(error.to_string().contains("legacy_cache_dir"));
    }
}
