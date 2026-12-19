use a4n_manga_record_worker_contract::{
    MANGA_ARTIFACT_LIST_OPERATION, MANGA_ARTIFACT_SAVE_OPERATION, MANGA_DELETION_PREVIEW_OPERATION,
    MANGA_PAGE_IMAGE_PREPARE_OPERATION, MANGA_PAGE_IMAGE_PUBLISH_OPERATION,
    MANGA_PIPELINE_BEGIN_WORKFLOW_OPERATION, MANGA_PIPELINE_CAPABILITY,
    MANGA_PIPELINE_SOURCE_OPERATION, MANGA_PIPELINE_STATUS_OPERATION,
    MANGA_PIPELINE_STATUSES_OPERATION, MANGA_PROMPT_UPDATE_OPERATION, MANGA_RECORD_CAPABILITY,
    MANGA_RECORD_DELETE_OPERATION, MANGA_RECORD_LIST_OPERATION, MANGA_RECORD_MUTATION_CAPABILITY,
    MANGA_RECORD_WORKER_CONTRACT_VERSION, MANGA_REFERENCE_BIND_OPERATION,
    MANGA_REFERENCE_PREPARE_OPERATION, MANGA_REFERENCE_PUBLISH_OPERATION,
    MANGA_SOURCE_PREPARE_OPERATION,
};
use a4n_worker_contract::{
    WORKER_CAPABILITIES_PATH, WORKER_HEALTH_PATH, WORKER_SCHEMA_VERSION, WorkerCapabilities,
    WorkerCapability, WorkerEnvelope, WorkerHealth, WorkerHealthStatus,
};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{MethodRouter, get, post},
};
use serde::{Serialize, de::DeserializeOwned};
use std::future::Future;

use super::{WorkerState, protocol::WorkerFailure};

pub(super) async fn health(State(state): State<WorkerState>, headers: HeaderMap) -> Response {
    if !state.authorized(&headers) {
        return unauthorized();
    }
    let status = match a4n_db::admin::check_database_health(state.database.connection()).await {
        Ok(_) => WorkerHealthStatus::Healthy,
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

pub(super) async fn capabilities(State(state): State<WorkerState>, headers: HeaderMap) -> Response {
    if !state.authorized(&headers) {
        return unauthorized();
    }
    Json(WorkerCapabilities {
        schema_version: WORKER_SCHEMA_VERSION,
        worker_id: state.worker_id.to_string(),
        capabilities: [
            MANGA_RECORD_CAPABILITY,
            MANGA_PIPELINE_CAPABILITY,
            MANGA_RECORD_MUTATION_CAPABILITY,
        ]
        .into_iter()
        .map(|name| WorkerCapability {
            name: name.into(),
            version: MANGA_RECORD_WORKER_CONTRACT_VERSION.into(),
            enabled: true,
        })
        .collect(),
    })
    .into_response()
}

fn command<T, O, F, Fut>(handler: F) -> MethodRouter<WorkerState>
where
    T: DeserializeOwned + Send + 'static,
    O: Serialize,
    F: FnOnce(WorkerState, WorkerEnvelope<T>) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<O, WorkerFailure>> + Send,
{
    post(
        move |State(state): State<WorkerState>,
              headers: HeaderMap,
              Json(request): Json<WorkerEnvelope<T>>| async move {
            a4n_worker_runtime::worker_command_response(
                state.authorized(&headers),
                request,
                |request| handler(state, request),
                unauthorized,
            )
            .await
        },
    )
}

fn unauthorized() -> Response {
    StatusCode::UNAUTHORIZED.into_response()
}

pub(super) fn router(state: WorkerState) -> axum::Router {
    axum::Router::new()
        .route(WORKER_HEALTH_PATH, get(health))
        .route(WORKER_CAPABILITIES_PATH, get(capabilities))
        .route(
            &format!(
                "/v1/commands/{}",
                a4n_manga_record_worker_contract::MANGA_PIPELINE_REQUEST_OPERATION
            ),
            post(super::pipeline_session::pipeline_request),
        )
        .route(
            &format!("/v1/commands/{MANGA_RECORD_LIST_OPERATION}"),
            command(|state, request| async move { state.list_page_prompts(request).await }),
        )
        .route(
            &format!("/v1/commands/{MANGA_PIPELINE_STATUS_OPERATION}"),
            command(|state, request| async move { state.pipeline_status(request).await }),
        )
        .route(
            &format!("/v1/commands/{MANGA_PIPELINE_STATUSES_OPERATION}"),
            command(|state, request| async move { state.pipeline_statuses(request).await }),
        )
        .route(
            &format!("/v1/commands/{MANGA_PIPELINE_SOURCE_OPERATION}"),
            command(|state, request| async move { state.prepare_pipeline_source(request).await }),
        )
        .route(
            &format!("/v1/commands/{MANGA_PIPELINE_BEGIN_WORKFLOW_OPERATION}"),
            command(|state, request| async move { state.begin_pipeline_workflow(request).await }),
        )
        .route(
            &format!("/v1/commands/{MANGA_SOURCE_PREPARE_OPERATION}"),
            command(|state, request| async move { state.prepare_standalone_source(request).await }),
        )
        .route(
            &format!("/v1/commands/{MANGA_ARTIFACT_LIST_OPERATION}"),
            command(|state, request| async move { state.list_artifacts(request).await }),
        )
        .route(
            &format!("/v1/commands/{MANGA_ARTIFACT_SAVE_OPERATION}"),
            command(|state, request| async move { state.save_artifact(request).await }),
        )
        .route(
            &format!("/v1/commands/{MANGA_PROMPT_UPDATE_OPERATION}"),
            command(|state, request| async move { state.update_prompt(request).await }),
        )
        .route(
            &format!("/v1/commands/{MANGA_DELETION_PREVIEW_OPERATION}"),
            command(|state, request| async move { state.preview_artifact_deletion(request).await }),
        )
        .route(
            &format!("/v1/commands/{MANGA_RECORD_DELETE_OPERATION}"),
            command(|state, request| async move { state.delete_record(request).await }),
        )
        .route(
            &format!("/v1/commands/{MANGA_REFERENCE_BIND_OPERATION}"),
            command(|state, request| async move { state.bind_reference_image(request).await }),
        )
        .route(
            &format!("/v1/commands/{MANGA_REFERENCE_PREPARE_OPERATION}"),
            command(|state, request| async move { state.prepare_reference_image(request).await }),
        )
        .route(
            &format!("/v1/commands/{MANGA_PAGE_IMAGE_PREPARE_OPERATION}"),
            command(|state, request| async move { state.prepare_page_image(request).await }),
        )
        .route(
            &format!("/v1/commands/{MANGA_PAGE_IMAGE_PUBLISH_OPERATION}"),
            command(|state, request| async move { state.publish_page_image(request).await }),
        )
        .route(
            &format!("/v1/commands/{MANGA_REFERENCE_PUBLISH_OPERATION}"),
            command(|state, request| async move { state.publish_reference_image(request).await }),
        )
        .with_state(state)
}
