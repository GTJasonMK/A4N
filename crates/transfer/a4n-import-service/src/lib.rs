use a4n_import_contract::{
    IMPORT_SERVICE_ADDR_ENV, IMPORT_SERVICE_DEFAULT_ADDR, IMPORT_SERVICE_NAME,
    ImportParseDocumentInput, ImportParseDocumentOutput, ImportReadMediaPackageZipInput,
    ImportReadPackageZipOutput, ImportReadThemePackageZipInput, ImportReadThemePackageZipOutput,
    MAX_PROJECT_TEXT_UPLOAD_BYTES, MAX_THEME_PACKAGE_BYTES,
};
use a4n_import_core::{read_media_package_zip, read_theme_package_zip};
use a4n_service_protocol::{
    HealthStatus, SIDECAR_HEALTH_PATH, ServiceError, ServiceErrorCode, ServiceHealth,
    ServiceRequest, ServiceResponse, known_service_health, redact_sensitive_message,
};
use axum::{
    Json, Router,
    extract::DefaultBodyLimit,
    routing::{get, post},
};

#[tokio::main]
pub async fn run() -> anyhow::Result<()> {
    a4n_sidecar_bootstrap::init_tracing(
        "A4N_IMPORT_SERVICE_LOG",
        "a4n_import_service=info,tower_http=warn",
    )?;
    let addr =
        a4n_sidecar_bootstrap::socket_addr(IMPORT_SERVICE_ADDR_ENV, IMPORT_SERVICE_DEFAULT_ADDR)?;
    let policy = a4n_service_protocol::sidecar_resource_policy(IMPORT_SERVICE_NAME)
        .expect("import sidecar must have a resource policy");
    let app = Router::new()
        .route(SIDECAR_HEALTH_PATH, get(healthz))
        .route(
            "/import/parse_document",
            post(parse_document_route).layer(DefaultBodyLimit::max(
                MAX_PROJECT_TEXT_UPLOAD_BYTES.div_ceil(3) * 4 + policy.json_body_limit_bytes,
            )),
        )
        .route(
            "/import/read_media_package_zip",
            post(read_media_package_zip_route).layer(DefaultBodyLimit::max(
                policy.body_limit(a4n_service_protocol::BodyLimitKind::Media),
            )),
        )
        .route(
            "/import/read_theme_package_zip",
            post(read_theme_package_zip_route).layer(DefaultBodyLimit::max(
                MAX_THEME_PACKAGE_BYTES.div_ceil(3) * 4 + policy.json_body_limit_bytes,
            )),
        )
        .layer(a4n_sidecar_bootstrap::concurrency_limit(
            policy.max_concurrent_requests,
        ));
    a4n_sidecar_bootstrap::serve_sidecar(app, addr, IMPORT_SERVICE_NAME).await
}

async fn healthz() -> Json<ServiceHealth> {
    Json(known_service_health(
        IMPORT_SERVICE_NAME,
        env!("CARGO_PKG_VERSION"),
        HealthStatus::Healthy,
    ))
}

async fn read_media_package_zip_route(
    Json(request): Json<ServiceRequest<ImportReadMediaPackageZipInput>>,
) -> Json<ServiceResponse<ImportReadPackageZipOutput>> {
    Json(request.execute_known_service(
        IMPORT_SERVICE_NAME,
        read_media_package_zip,
        operation_error,
    ))
}

async fn read_theme_package_zip_route(
    Json(request): Json<ServiceRequest<ImportReadThemePackageZipInput>>,
) -> Json<ServiceResponse<ImportReadThemePackageZipOutput>> {
    Json(request.execute_known_service(
        IMPORT_SERVICE_NAME,
        read_theme_package_zip,
        operation_error,
    ))
}

fn operation_error(error: impl std::fmt::Display) -> ServiceError {
    ServiceError::non_retryable(
        ServiceErrorCode::ConfigurationError,
        redact_sensitive_message(error.to_string()),
    )
}

async fn parse_document_route(
    Json(request): Json<ServiceRequest<ImportParseDocumentInput>>,
) -> Json<ServiceResponse<ImportParseDocumentOutput>> {
    Json(request.execute_known_service(
        IMPORT_SERVICE_NAME,
        a4n_import_core::parse_document,
        operation_error,
    ))
}
