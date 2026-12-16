use a4n_api_contract::video::{
    VideoAssemblyPlanningApplicationPort, VideoAssemblyPostprocessApplicationPort,
    VideoAssemblyPushApplicationPort,
};
use a4n_video_host_contract::preparation::{PrepareAssemblyInsertInput, VideoPreparationPort};
use a4n_video_record_worker_contract::{
    AssemblyPostprocessEditRecordInput, AssemblyPushStatusInput, AssemblyRecordsInput,
    CreateAssemblyPushRecordInput, PrepareAssemblyPostprocessEditInput,
    VIDEO_ASSEMBLY_CREATE_POSTPROCESS_OPERATION, VIDEO_ASSEMBLY_CREATE_PUSH_OPERATION,
    VIDEO_ASSEMBLY_PREPARE_INSERT_OPERATION, VIDEO_ASSEMBLY_PREPARE_POSTPROCESS_OPERATION,
    VIDEO_ASSEMBLY_RECORDS_OPERATION, VIDEO_ASSEMBLY_UPDATE_PUSH_STATUS_OPERATION, WorkerEnvelope,
};
use a4n_worker_contract::validate_optional_project_scope;
use a4n_worker_db_adapter::map_app_error;
use axum::{Json, Router, extract::State, http::HeaderMap, response::Response, routing::post};

use crate::{
    VideoRecordApplication, WorkerState, command_response, validate_request,
    validate_required_project_scope,
};

pub(crate) fn routes() -> Router<WorkerState> {
    Router::new()
        .route(
            &format!("/v1/commands/{VIDEO_ASSEMBLY_RECORDS_OPERATION}"),
            post(records),
        )
        .route(
            &format!("/v1/commands/{VIDEO_ASSEMBLY_PREPARE_INSERT_OPERATION}"),
            post(prepare_insert),
        )
        .route(
            &format!("/v1/commands/{VIDEO_ASSEMBLY_PREPARE_POSTPROCESS_OPERATION}"),
            post(prepare_postprocess),
        )
        .route(
            &format!("/v1/commands/{VIDEO_ASSEMBLY_CREATE_POSTPROCESS_OPERATION}"),
            post(create_postprocess),
        )
        .route(
            &format!("/v1/commands/{VIDEO_ASSEMBLY_CREATE_PUSH_OPERATION}"),
            post(create_push),
        )
        .route(
            &format!("/v1/commands/{VIDEO_ASSEMBLY_UPDATE_PUSH_STATUS_OPERATION}"),
            post(update_push_status),
        )
}

async fn records(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<AssemblyRecordsInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| async {
        validate_request(&request, VIDEO_ASSEMBLY_RECORDS_OPERATION)?;
        validate_required_project_scope(&request, request.payload.project_id)?;
        let user_id = request.principal.require_user_id()?;
        VideoRecordApplication::new(state.database.clone())
            .assembly_records(user_id, request.payload)
            .await
            .map_err(map_app_error)
    })
    .await
}

async fn prepare_insert(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<PrepareAssemblyInsertInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| async {
        validate_request(&request, VIDEO_ASSEMBLY_PREPARE_INSERT_OPERATION)?;
        validate_required_project_scope(&request, request.payload.project_id)?;
        let user_id = request.principal.require_user_id()?;
        VideoRecordApplication::new(state.database.clone())
            .prepare_assembly_insert(user_id, request.payload)
            .await
            .map_err(map_app_error)
    })
    .await
}

async fn prepare_postprocess(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<PrepareAssemblyPostprocessEditInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| async {
        validate_request(&request, VIDEO_ASSEMBLY_PREPARE_POSTPROCESS_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        let response = VideoRecordApplication::new(state.database.clone())
            .prepare_assembly_postprocess_edit(user_id, request.payload)
            .await
            .map_err(map_app_error)?;
        validate_optional_project_scope(request.project_id, response.project_id)?;
        Ok(response)
    })
    .await
}

async fn create_postprocess(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<AssemblyPostprocessEditRecordInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| async {
        validate_request(&request, VIDEO_ASSEMBLY_CREATE_POSTPROCESS_OPERATION)?;
        validate_required_project_scope(&request, request.payload.project_id)?;
        let user_id = request.principal.require_user_id()?;
        VideoRecordApplication::new(state.database.clone())
            .create_assembly_postprocess_edit_record(user_id, request.payload)
            .await
            .map_err(map_app_error)
    })
    .await
}

async fn create_push(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<CreateAssemblyPushRecordInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| async {
        validate_request(&request, VIDEO_ASSEMBLY_CREATE_PUSH_OPERATION)?;
        validate_required_project_scope(&request, request.payload.project_id)?;
        let user_id = request.principal.require_user_id()?;
        VideoRecordApplication::new(state.database.clone())
            .create_assembly_push_record(user_id, request.payload)
            .await
            .map_err(map_app_error)
    })
    .await
}

async fn update_push_status(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<AssemblyPushStatusInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| async {
        validate_request(&request, VIDEO_ASSEMBLY_UPDATE_PUSH_STATUS_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        let input = request.payload;
        if request.project_id.is_some() {
            let record = super::required_video(state.database.connection(), input.video_id)
                .await
                .map_err(map_app_error)?;
            validate_optional_project_scope(request.project_id, record.project_id)?;
        }
        VideoRecordApplication::new(state.database.clone())
            .update_assembly_push_status(user_id, input.video_id, input.input)
            .await
            .map_err(map_app_error)
    })
    .await
}
