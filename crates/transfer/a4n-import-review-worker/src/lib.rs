//! PostgreSQL-backed import-review read worker.

use std::{net::SocketAddr, sync::Arc};

use a4n_db::DbHandle;
use a4n_domain::collaboration::ProjectAccessRole;
use a4n_domain::import_review::{ImportReviewCreateInput, ImportReviewRecord};
use a4n_import_review_core::{calculate_dedup, summary_from_parts};
use a4n_import_review_worker_contract::{
    CheckImportDedupInput, IMPORT_REVIEW_DEDUP_OPERATION, IMPORT_REVIEW_DELETE_OPERATION,
    IMPORT_REVIEW_DETAIL_OPERATION, IMPORT_REVIEW_LIST_INDEX_OPERATION,
    IMPORT_REVIEW_LIST_OPERATION, IMPORT_REVIEW_MUTATION_CAPABILITY, IMPORT_REVIEW_READ_CAPABILITY,
    IMPORT_REVIEW_READ_WORKER_CONTRACT_VERSION, IMPORT_REVIEW_READ_WORKER_ID,
    IMPORT_REVIEW_REJECT_OPERATION, IMPORT_VALIDATE_FAMILY_MANIFEST_OPERATION,
    ImportProjectReviewsInput, ImportReviewIdInput, ImportReviewListItem, ImportReviewSummary,
    ProjectFamilyPackage,
};
use a4n_worker_contract::WORKER_AUTH_HEADER;
use a4n_worker_contract::{
    WORKER_CAPABILITIES_PATH, WORKER_HEALTH_PATH, WORKER_SCHEMA_VERSION, WorkerCapabilities,
    WorkerCapability, WorkerEnvelope, WorkerFailure, WorkerHealth, WorkerHealthStatus,
    WorkerPrincipalKind,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, FromRequest, Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};

const WORKER_ADDR_ENV: &str = "A4N_IMPORT_REVIEW_READ_WORKER_ADDR";
const DATABASE_URL_ENV: &str = "A4N_DATABASE_URL";
const WORKER_TOKEN_ENV: &str = "A4N_IMPORT_REVIEW_READ_WORKER_TOKEN";
const DEFAULT_ADDR: &str = "127.0.0.1:47665";

#[derive(Clone)]
pub struct ImportReviewWorker {
    state: WorkerState,
}

#[derive(Clone)]
struct WorkerState {
    database: DbHandle,
    worker_id: Arc<str>,
    auth_token: Arc<str>,
}

mod mutations;
mod reads;

impl ImportReviewWorker {
    pub fn new(
        database: DbHandle,
        worker_id: impl Into<String>,
        auth_token: impl Into<String>,
    ) -> Self {
        Self {
            state: WorkerState {
                database,
                worker_id: Arc::<str>::from(worker_id.into()),
                auth_token: Arc::<str>::from(auth_token.into()),
            },
        }
    }

    pub fn router(&self) -> Router {
        Router::new()
            .route(WORKER_HEALTH_PATH, get(health))
            .route(WORKER_CAPABILITIES_PATH, get(capabilities))
            .route("/v1/commands/import_review.read.list", post(list))
            .route(
                "/v1/commands/import_review.read.list_index",
                post(list_index),
            )
            .route("/v1/commands/import_review.read.detail", post(detail))
            .route("/v1/commands/import_review.read.dedup", post(dedup))
            .route("/v1/commands/import_review.mutation.delete", post(delete))
            .route("/v1/commands/import_review.mutation.reject", post(reject))
            .route(
                &format!("/v1/commands/{IMPORT_VALIDATE_FAMILY_MANIFEST_OPERATION}"),
                // The normalized manifest can be larger than the compressed upload.
                post(validate_family_manifest).layer(DefaultBodyLimit::disable()),
            )
            .with_state(self.state.clone())
    }

    pub async fn serve(self, address: SocketAddr) -> anyhow::Result<()> {
        let listener = tokio::net::TcpListener::bind(address).await?;
        axum::serve(listener, self.router())
            .with_graceful_shutdown(a4n_worker_runtime::wait_for_shutdown_signal())
            .await
            .map_err(anyhow::Error::from)
    }
}

pub fn run() -> anyhow::Result<()> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(async_main())
}

async fn async_main() -> anyhow::Result<()> {
    a4n_worker_runtime::init_worker_tracing();
    let database_url = a4n_config::required_non_empty_env_string(DATABASE_URL_ENV)?;
    a4n_config::validate_postgres_database_url(DATABASE_URL_ENV, &database_url)?;
    let auth_token = a4n_config::required_non_empty_env_string(WORKER_TOKEN_ENV)?;
    let address = a4n_config::worker_listen_addr(WORKER_ADDR_ENV, DEFAULT_ADDR)?;
    let database = DbHandle::connect(database_url).await?;
    ImportReviewWorker::new(database, IMPORT_REVIEW_READ_WORKER_ID, auth_token)
        .serve(address)
        .await
}

async fn health(State(state): State<WorkerState>, headers: HeaderMap) -> Response {
    if !state.authorized(&headers) {
        return unauthorized();
    }
    let status = match state.database.ping().await {
        Ok(()) => WorkerHealthStatus::Healthy,
        Err(_) => WorkerHealthStatus::Degraded,
    };
    Json(WorkerHealth {
        schema_version: WORKER_SCHEMA_VERSION,
        worker_id: state.worker_id.to_string(),
        status,
        version: env!("CARGO_PKG_VERSION").into(),
    })
    .into_response()
}

async fn capabilities(State(state): State<WorkerState>, headers: HeaderMap) -> Response {
    if !state.authorized(&headers) {
        return unauthorized();
    }
    Json(WorkerCapabilities {
        schema_version: WORKER_SCHEMA_VERSION,
        worker_id: state.worker_id.to_string(),
        capabilities: vec![
            WorkerCapability {
                name: IMPORT_REVIEW_READ_CAPABILITY.into(),
                version: IMPORT_REVIEW_READ_WORKER_CONTRACT_VERSION.into(),
                enabled: true,
            },
            WorkerCapability {
                name: IMPORT_REVIEW_MUTATION_CAPABILITY.into(),
                version: IMPORT_REVIEW_READ_WORKER_CONTRACT_VERSION.into(),
                enabled: true,
            },
        ],
    })
    .into_response()
}

async fn list(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<ImportProjectReviewsInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| state.list(request)).await
}

async fn list_index(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<ImportProjectReviewsInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| {
        state.list_index(request)
    })
    .await
}

async fn detail(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<ImportReviewIdInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| state.detail(request)).await
}

async fn dedup(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<CheckImportDedupInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| state.dedup(request)).await
}

async fn delete(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<ImportReviewIdInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| state.delete(request)).await
}

async fn reject(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<ImportReviewIdInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| state.reject(request)).await
}

async fn validate_family_manifest(State(state): State<WorkerState>, request: Request) -> Response {
    if !state.authorized(request.headers()) {
        return unauthorized();
    }
    let Json(request) =
        match Json::<WorkerEnvelope<ProjectFamilyPackage>>::from_request(request, &state).await {
            Ok(request) => request,
            Err(error) => return error.into_response(),
        };
    a4n_worker_runtime::worker_command_response(
        true,
        request,
        |request| async move {
            validate_request(&request, IMPORT_VALIDATE_FAMILY_MANIFEST_OPERATION)?;
            request.principal.require_user_id()?;
            tokio::task::spawn_blocking(move || {
                a4n_import_review_core::validate_family_package_manifest(&request.payload)
                    .map_err(WorkerFailure::invalid_request)
            })
            .await
            .map_err(a4n_worker_db_adapter::map_database_error)?
        },
        unauthorized,
    )
    .await
}

async fn command_response<T, O, F, Fut>(
    state: &WorkerState,
    headers: &HeaderMap,
    request: WorkerEnvelope<T>,
    command: F,
) -> Response
where
    T: serde::Serialize + Clone,
    O: serde::Serialize,
    F: FnOnce(WorkerEnvelope<T>) -> Fut,
    Fut: std::future::Future<Output = Result<O, WorkerFailure>>,
{
    a4n_worker_runtime::worker_command_response(
        state.authorized(headers),
        request,
        command,
        unauthorized,
    )
    .await
}

impl WorkerState {
    fn authorized(&self, headers: &HeaderMap) -> bool {
        a4n_worker_runtime::worker_token_authorized(
            headers,
            WORKER_AUTH_HEADER,
            self.auth_token.as_bytes(),
        )
    }
}

async fn verify_editor(
    database: &DbHandle,
    project_id: i64,
    user_id: i64,
) -> Result<(), WorkerFailure> {
    a4n_db::collaboration::verify_project_permission(
        database.connection(),
        project_id,
        user_id,
        ProjectAccessRole::Editor,
    )
    .await
    .map(|_| ())
    .map_err(a4n_worker_db_adapter::map_collaboration_db_error)
}

fn validate_request<T: serde::Serialize>(
    request: &WorkerEnvelope<T>,
    operation: &str,
) -> Result<(), WorkerFailure> {
    request.validate_worker_command(
        operation,
        IMPORT_REVIEW_READ_WORKER_ID,
        "import review read worker",
    )?;
    request
        .principal
        .require_kind(WorkerPrincipalKind::User, "仅允许用户 principal")
}

async fn review_for_editor(
    database: &DbHandle,
    user_id: i64,
    review_id: i64,
) -> Result<ImportReviewRecord, WorkerFailure> {
    WorkerFailure::require_positive_id(review_id, "review_id")?;
    let review = a4n_db::import_review::import_review_by_id(database.connection(), review_id)
        .await
        .map_err(a4n_worker_db_adapter::map_database_error)?
        .ok_or_else(|| {
            WorkerFailure::not_found(format!("导入审核不存在: review_id={review_id}"))
        })?;
    verify_editor(database, review.project_id, user_id).await?;
    Ok(review)
}

fn summary_from_record(
    review: ImportReviewRecord,
) -> Result<ImportReviewSummary, a4n_error::AppError> {
    summary_from_parts(
        review.id,
        ImportReviewCreateInput {
            project_id: review.project_id,
            filename: review.filename,
            analysis_result: review.analysis_result,
        },
        &review.review_status,
        review.created_at.to_string(),
        review.updated_at.to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_summary_preserves_persisted_fields() {
        let review = ImportReviewRecord {
            id: 4,
            project_id: 8,
            filename: "chapters.md".into(),
            analysis_result: Default::default(),
            review_status: "pending".into(),
            created_at: Default::default(),
            updated_at: Default::default(),
        };
        let created_at = review.created_at.to_string();
        let summary = summary_from_record(review).unwrap();
        assert_eq!(summary.id, 4);
        assert_eq!(summary.project_id, 8);
        assert_eq!(summary.filename, "chapters.md");
        assert_eq!(summary.created_at, created_at);
    }
}

fn mutation_error(error: a4n_db::import_review::ImportReviewMutationError) -> WorkerFailure {
    match error {
        a4n_db::import_review::ImportReviewMutationError::Database(error) => {
            a4n_worker_db_adapter::map_database_error(error)
        }
        a4n_db::import_review::ImportReviewMutationError::NotFound(message) => {
            WorkerFailure::not_found(message)
        }
        a4n_db::import_review::ImportReviewMutationError::InvalidArgument(message) => {
            WorkerFailure::invalid_request(message)
        }
        a4n_db::import_review::ImportReviewMutationError::InvalidState { current, operation } => {
            WorkerFailure::conflict(format!("{current}: {operation}"))
        }
    }
}

fn app_error(error: a4n_error::AppError) -> WorkerFailure {
    match error {
        a4n_error::AppError::InvalidArgument(message) => WorkerFailure::invalid_request(message),
        a4n_error::AppError::NotFound(message) => WorkerFailure::not_found(message),
        a4n_error::AppError::Forbidden(message) | a4n_error::AppError::Unauthorized(message) => {
            WorkerFailure::unauthorized(message)
        }
        a4n_error::AppError::InvalidState { current, .. }
        | a4n_error::AppError::ConfigError(current) => WorkerFailure::conflict(current),
        error => WorkerFailure::unavailable(error.to_string()),
    }
}

fn unauthorized() -> Response {
    StatusCode::UNAUTHORIZED.into_response()
}
