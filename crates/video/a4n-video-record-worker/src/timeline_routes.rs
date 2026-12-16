use super::{
    HeaderMap, Json, Response, Router, State, VideoRecordApplication, WorkerState,
    command_response, post, unauthorized, validate_request, validate_required_project_scope,
};
use a4n_api_contract::video::VIDEO_GENERATION_BODY_LIMIT_BYTES;
use a4n_video_host_contract::preparation::VideoPreparationPort;
use a4n_video_host_contract::timeline::{
    PrepareInsertedSegmentDraftInput, ValidateInsertedSegmentOutputInput,
};
use a4n_video_record_worker_contract::*;
use a4n_worker_contract::WorkerFailure;
use a4n_worker_runtime::worker_command_response;
use axum::extract::{DefaultBodyLimit, FromRequest, Request};
use axum::response::IntoResponse;
use serde::de::DeserializeOwned;

pub(super) fn routes() -> Router<WorkerState> {
    Router::new()
        .route(&path(VIDEO_TIMELINE_GET_OPERATION), post(get))
        .route(&path(VIDEO_TIMELINE_COMMIT_OPERATION), post(commit))
        .route(&path(VIDEO_TIMELINE_MOVE_OPERATION), post(move_item))
        .route(&path(VIDEO_TIMELINE_DELETE_OPERATION), post(delete))
        .route(
            &path(VIDEO_TIMELINE_PREPARE_INSERT_OPERATION),
            post(prepare_insert).layer(DefaultBodyLimit::max(
                VIDEO_GENERATION_BODY_LIMIT_BYTES + 4 * 1024, // Allow for the authenticated Worker envelope.
            )),
        )
        .route(
            &path(VIDEO_TIMELINE_VALIDATE_INSERT_OUTPUT_OPERATION),
            post(validate_insert_output).layer(DefaultBodyLimit::max(
                VIDEO_GENERATION_BODY_LIMIT_BYTES + 4 * 1024,
            )),
        )
}

fn path(operation: &str) -> String {
    format!("/v1/commands/{operation}")
}

async fn get(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<GetVideoTimelineInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| async {
        validate_request(&request, VIDEO_TIMELINE_GET_OPERATION)?;
        validate_required_project_scope(&request, request.payload.project_id)?;
        let user_id = request.principal.require_user_id()?;
        VideoRecordApplication::new(state.database.clone())
            .get_video_timeline(user_id, request.payload)
            .await
            .map_err(a4n_worker_db_adapter::map_app_error)
    })
    .await
}

fn timeline_mutation_user<T: serde::Serialize>(
    request: &WorkerEnvelope<T>,
    operation: &str,
) -> Result<i64, WorkerFailure> {
    validate_request(request, operation)?;
    if request.project_id.is_some() || request.root_project_id.is_some() {
        return Err(WorkerFailure::invalid_request(
            "时间线修改按持久化的时间线确定项目范围",
        ));
    }
    request.principal.require_user_id()
}

async fn commit(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<CommitInsertedSegmentDraftInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| async {
        let user_id = timeline_mutation_user(&request, VIDEO_TIMELINE_COMMIT_OPERATION)?;
        VideoRecordApplication::new(state.database.clone())
            .commit_inserted_segment_draft(user_id, request.payload)
            .await
            .map_err(a4n_worker_db_adapter::map_app_error)
    })
    .await
}

async fn move_item(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<MoveInsertedSegmentInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| async {
        let user_id = timeline_mutation_user(&request, VIDEO_TIMELINE_MOVE_OPERATION)?;
        VideoRecordApplication::new(state.database.clone())
            .move_video_timeline_item(user_id, request.payload)
            .await
            .map_err(a4n_worker_db_adapter::map_app_error)
    })
    .await
}

async fn delete(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<DeleteInsertedSegmentInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| async {
        let user_id = timeline_mutation_user(&request, VIDEO_TIMELINE_DELETE_OPERATION)?;
        VideoRecordApplication::new(state.database.clone())
            .delete_video_timeline_item(user_id, request.payload)
            .await
            .map_err(a4n_worker_db_adapter::map_app_error)
    })
    .await
}

async fn prepare_insert(State(state): State<WorkerState>, request: Request) -> Response {
    let request = match inserted_request::<PrepareInsertedSegmentDraftInput>(&state, request).await
    {
        Ok(request) => request,
        Err(error) => return error,
    };
    worker_command_response(
        true,
        request,
        |request| async {
            validate_request(&request, VIDEO_TIMELINE_PREPARE_INSERT_OPERATION)?;
            validate_required_project_scope(&request, request.payload.project_id)?;
            let user_id = request.principal.require_user_id()?;
            VideoRecordApplication::new(state.database.clone())
                .prepare_inserted_segment_draft(user_id, request.payload)
                .await
                .map_err(a4n_worker_db_adapter::map_app_error)
        },
        unauthorized,
    )
    .await
}

async fn validate_insert_output(State(state): State<WorkerState>, request: Request) -> Response {
    let request =
        match inserted_request::<ValidateInsertedSegmentOutputInput>(&state, request).await {
            Ok(request) => request,
            Err(error) => return error,
        };
    worker_command_response(
        true,
        request,
        |request| async {
            validate_request(&request, VIDEO_TIMELINE_VALIDATE_INSERT_OUTPUT_OPERATION)?;
            validate_required_project_scope(&request, request.payload.project_id)?;
            let user_id = request.principal.require_user_id()?;
            VideoRecordApplication::new(state.database.clone())
                .validate_inserted_segment_output(user_id, request.payload)
                .await
                .map_err(a4n_worker_db_adapter::map_app_error)
        },
        unauthorized,
    )
    .await
}

async fn inserted_request<T: DeserializeOwned>(
    state: &WorkerState,
    request: Request,
) -> Result<WorkerEnvelope<T>, Response> {
    if !state.authorized(request.headers()) {
        return Err(unauthorized());
    }
    Json::<WorkerEnvelope<T>>::from_request(request, state)
        .await
        .map(|Json(request)| request)
        .map_err(IntoResponse::into_response)
}
