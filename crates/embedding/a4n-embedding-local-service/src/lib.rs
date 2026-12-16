mod handlers;

use a4n_domain::{ProviderError, embedding::EmbeddingBackendKind};
use a4n_embedding_contract::EmbedTextsPayload;
use a4n_embedding_fastembed::FastEmbedProvider;
use a4n_embedding_provider_contract::EmbeddingProvider;
use a4n_service_protocol::{
    EMBEDDING_LOCAL_SERVICE_NAME, EMBEDDING_MODEL_DELETE_PATH,
    EMBEDDING_MODEL_DOWNLOAD_EVENTS_PATH, EMBEDDING_MODEL_DOWNLOAD_INFO_PATH,
    EMBEDDING_MODELS_PATH,
};
use axum::{Router, routing::post};

#[tokio::main]
pub async fn run() -> anyhow::Result<()> {
    a4n_sidecar_bootstrap::init_tracing(
        "A4N_EMBEDDING_LOCAL_SERVICE_LOG",
        "a4n_embedding_local_service=info,tower_http=warn",
    )?;
    let cache_dir = handlers::models::resolve_cache_dir()?;
    a4n_sidecar_bootstrap::ensure_data_directory_manifest(
        &cache_dir,
        "embedding-model-cache",
        "rebuildable_cache",
        1,
        false,
        "delete_and_redownload",
        serde_json::json!({"contents": "fastembed model files"}),
    )?;
    let removed = a4n_embedding_fastembed::remove_incomplete_fastembed_model_caches(&cache_dir)?;
    if !removed.is_empty() {
        tracing::warn!(?removed, "removed incomplete fastembed model caches");
    }
    let routes = Router::new()
        .route(EMBEDDING_MODELS_PATH, post(handlers::models::list_models))
        .route(
            EMBEDDING_MODEL_DOWNLOAD_INFO_PATH,
            post(handlers::models::model_download_info),
        )
        .route(
            EMBEDDING_MODEL_DOWNLOAD_EVENTS_PATH,
            post(handlers::events::download_model_events),
        )
        .route(
            EMBEDDING_MODEL_DELETE_PATH,
            post(handlers::models::delete_model),
        );
    a4n_embedding_sidecar::serve(
        EMBEDDING_LOCAL_SERVICE_NAME,
        env!("CARGO_PKG_VERSION"),
        embedding_provider,
        routes,
    )
    .await
}

fn embedding_provider(
    payload: &EmbedTextsPayload,
) -> Result<Box<dyn EmbeddingProvider>, ProviderError> {
    a4n_embedding_sidecar::build_provider(payload, |backend, model| {
        if backend != EmbeddingBackendKind::FastEmbed
            || payload.base_url.is_some()
            || payload.api_key.is_some()
        {
            return Err(ProviderError::Configuration(
                "embedding-local 只接受无 API 参数的 FastEmbed 配置".into(),
            ));
        }
        Ok(Box::new(FastEmbedProvider::try_new(
            model,
            payload.batch_size,
            handlers::models::resolve_cache_dir()?,
        )?))
    })
}
