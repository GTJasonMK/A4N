use a4n_service_protocol::EMBEDDING_SERVICE_NAME;
use axum::Router;

pub(crate) async fn run() -> anyhow::Result<()> {
    a4n_sidecar_bootstrap::init_tracing(
        "A4N_EMBEDDING_SERVICE_LOG",
        "a4n_embedding_service=info,tower_http=warn",
    )?;
    a4n_embedding_sidecar::serve(
        EMBEDDING_SERVICE_NAME,
        env!("CARGO_PKG_VERSION"),
        crate::handlers::embedding::embedding_provider,
        Router::new(),
    )
    .await
}
