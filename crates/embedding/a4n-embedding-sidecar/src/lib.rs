mod protocol;

use a4n_domain::{
    ProviderError,
    embedding::{EmbeddingBackendKind, embedding_provider_capabilities},
};
use a4n_embedding_contract::{EmbedTextsOutput, EmbedTextsPayload};
use a4n_embedding_provider_contract::EmbeddingProvider;
use a4n_service_protocol::{
    BodyLimitKind, EMBEDDING_EMBED_TEXTS_PATH, HealthStatus, SIDECAR_HEALTH_PATH, ServiceRequest,
    ServiceResponse, known_service_health, sidecar_resource_policy,
};
use axum::{
    Json, Router,
    extract::DefaultBodyLimit,
    routing::{get, post},
};

pub use protocol::{service_error, validate_embedding_request};

pub type ProviderFactory =
    fn(&EmbedTextsPayload) -> Result<Box<dyn EmbeddingProvider>, ProviderError>;

pub async fn serve(
    service: &'static str,
    version: &'static str,
    factory: ProviderFactory,
    routes: Router,
) -> anyhow::Result<()> {
    let entry = a4n_process_catalog::service_catalog_entry_ref(service)
        .expect("embedding service must be registered");
    let addr = a4n_sidecar_bootstrap::socket_addr(&entry.addr_env, &entry.default_addr)?;
    let policy =
        sidecar_resource_policy(service).expect("embedding service must have a resource policy");
    let app = routes
        .route(
            SIDECAR_HEALTH_PATH,
            get(move || async move {
                Json(known_service_health(
                    service,
                    version,
                    HealthStatus::Healthy,
                ))
            }),
        )
        .route(
            EMBEDDING_EMBED_TEXTS_PATH,
            post(move |Json(request)| async move { embed_texts(service, factory, request).await }),
        )
        .layer(DefaultBodyLimit::max(
            policy.body_limit(BodyLimitKind::Json),
        ))
        .layer(a4n_sidecar_bootstrap::concurrency_limit(
            policy.max_concurrent_requests,
        ));
    a4n_sidecar_bootstrap::serve_sidecar(app, addr, service).await
}

async fn embed_texts(
    service: &'static str,
    factory: ProviderFactory,
    request: ServiceRequest<EmbedTextsPayload>,
) -> Json<ServiceResponse<EmbedTextsOutput>> {
    if let Err(error) = validate_embedding_request(service, &request) {
        return Json(request.error_response(error));
    }
    let trace_id = request.trace_context.trace_id;
    let result = async {
        let provider = factory(&request.payload)?;
        let (embeddings, identity) = provider.embed_with_identity(request.payload.texts).await?;
        Ok(EmbedTextsOutput {
            identity,
            embeddings,
        })
    }
    .await;
    Json(ServiceResponse::from_result(
        trace_id,
        result,
        service_error,
    ))
}

pub fn build_provider(
    payload: &EmbedTextsPayload,
    select: impl FnOnce(EmbeddingBackendKind, &str) -> Result<Box<dyn EmbeddingProvider>, ProviderError>,
) -> Result<Box<dyn EmbeddingProvider>, ProviderError> {
    payload
        .identity
        .validate_for(a4n_domain::provider_access::ModelModality::Embedding)
        .and_then(|_| {
            payload
                .identity
                .validate_api_key(payload.api_key.as_deref())
        })
        .map_err(ProviderError::Configuration)?;
    let model = payload.model.trim();
    if model.is_empty() {
        return Err(ProviderError::Configuration(
            "embedding sidecar 模型名不能为空".into(),
        ));
    }
    if payload.dimension == 0 {
        return Err(ProviderError::Configuration(
            "embedding sidecar 向量维度必须大于 0".into(),
        ));
    }
    if payload.batch_size == 0 {
        return Err(ProviderError::Configuration(
            "embedding sidecar batch_size 必须大于 0".into(),
        ));
    }
    let backend_id = payload.identity.adapter.backend_id();
    let backend = embedding_provider_capabilities(backend_id).ok_or_else(|| {
        ProviderError::Configuration(format!("embedding sidecar 不支持 backend={backend_id}"))
    })?;
    let provider = select(backend.kind, model)?;
    if provider.dimension() != payload.dimension {
        return Err(ProviderError::Configuration(format!(
            "embedding 配置向量维度为 {}，但模型 {} 实际输出 {} 维",
            payload.dimension,
            provider.model_name(),
            provider.dimension(),
        )));
    }
    Ok(provider)
}
