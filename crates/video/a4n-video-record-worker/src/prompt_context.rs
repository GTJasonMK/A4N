use a4n_api_contract::video::VIDEO_GENERATION_BODY_LIMIT_BYTES;
use a4n_domain::prompt_language::PromptOutputLanguage;
use a4n_error::AppError;
use a4n_prompt::request::compact_json_with_root_key_order;
use a4n_video_host_contract::preparation::{
    PrepareVideoPromptMaterialsInput, PublishChapterVideoPromptsInput,
    ValidateVideoSegmentPlanInput, VideoPreparationPort,
};
use a4n_video_host_contract::prompt_context::{
    FramePromptMode, PrepareVideoPromptContextInput, PreparedVideoPromptContext, VideoPromptContext,
};
use a4n_video_host_contract::prompt_output::ValidateVideoPromptOutputInput;
use a4n_video_record_worker_contract::{
    VIDEO_PROMPT_GENERATE_OPERATION, VIDEO_PROMPT_PREPARE_CONTEXT_OPERATION,
    VIDEO_PROMPT_PREPARE_MATERIALS_OPERATION, VIDEO_PROMPT_PUBLISH_OPERATION,
    VIDEO_PROMPT_VALIDATE_OUTPUT_OPERATION, VIDEO_PROMPT_VALIDATE_SEGMENT_PLAN_OPERATION,
};
use a4n_worker_contract::{WorkerEnvelope, WorkerFailure, WorkerPrincipalKind, WorkerResponse};
use a4n_worker_runtime::worker_command_response;
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, FromRequest, Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use super::{WorkerState, unauthorized, validate_request, validate_required_project_scope};

mod final_video;
mod frame_context;
mod frame_prompts;
mod planning;
mod public_context;
mod references;
mod rules;

const VIDEO_PAYLOAD_ROOT_KEY_ORDER: &[&str] = &[
    "task",
    "constraints",
    "output_contract",
    "chapter",
    "previous_steps",
    "current_segment",
    "reference_asset_summaries",
    "input_frames",
];

#[derive(Clone, Copy)]
enum VideoPromptContractMode {
    Api,
    Chat,
}

struct VideoPromptCommonConstraintInput<'a> {
    rules: &'a Map<String, Value>,
    mode: VideoPromptContractMode,
    style: &'a str,
    prompt_output_language: PromptOutputLanguage,
    duration_secs: i32,
    aspect_ratio: &'a str,
    reference_ids: &'a Value,
}

pub(super) fn routes() -> Router<WorkerState> {
    Router::new()
        .route(
            &format!("/v1/commands/{VIDEO_PROMPT_PREPARE_CONTEXT_OPERATION}"),
            post(prepare),
        )
        .route(
            &format!("/v1/commands/{VIDEO_PROMPT_PREPARE_MATERIALS_OPERATION}"),
            post(prepare_materials),
        )
        .route(
            &format!("/v1/commands/{VIDEO_PROMPT_VALIDATE_SEGMENT_PLAN_OPERATION}"),
            post(validate_segment_plan),
        )
        .route(
            &format!("/v1/commands/{VIDEO_PROMPT_VALIDATE_OUTPUT_OPERATION}"),
            post(validate_output),
        )
        .route(
            &format!("/v1/commands/{VIDEO_PROMPT_PUBLISH_OPERATION}"),
            post(publish),
        )
        .route(
            &format!("/v1/commands/{VIDEO_PROMPT_GENERATE_OPERATION}"),
            post(super::prompt_generation::generate),
        )
        .route(
            &format!(
                "/v1/commands/{}",
                a4n_video_record_worker_contract::VIDEO_PROMPT_OPTIMIZE_OPERATION
            ),
            post(super::prompt_generation::optimize),
        )
        .layer(DefaultBodyLimit::max(
            VIDEO_GENERATION_BODY_LIMIT_BYTES + 4 * 1024,
        ))
}

pub(super) async fn prepare_materials(
    State(state): State<WorkerState>,
    request: Request,
) -> Response {
    let request = match validation_request::<PrepareVideoPromptMaterialsInput<'static>>(
        &state, request,
    )
    .await
    {
        Ok(request) => request,
        Err(response) => return response,
    };
    worker_command_response(
        true,
        request,
        |request| async move {
            validate_request(&request, VIDEO_PROMPT_PREPARE_MATERIALS_OPERATION)?;
            validate_required_project_scope(&request, request.payload.project_id)?;
            let user_id = request.principal.require_user_id()?;
            WorkerFailure::require_positive_id(request.payload.chapter_id, "chapter_id")?;
            crate::VideoRecordApplication::new(state.database)
                .prepare_prompt_materials(user_id, request.payload)
                .await
                .map_err(a4n_worker_db_adapter::map_app_error)
        },
        unauthorized,
    )
    .await
}

pub(super) async fn publish(State(state): State<WorkerState>, request: Request) -> Response {
    let request = match validation_request::<PublishChapterVideoPromptsInput>(&state, request).await
    {
        Ok(request) => request,
        Err(response) => return response,
    };
    worker_command_response(
        true,
        request,
        |request| async move {
            validate_request(&request, VIDEO_PROMPT_PUBLISH_OPERATION)?;
            validate_required_project_scope(&request, request.payload.project_id)?;
            let user_id = request.principal.require_user_id()?;
            WorkerFailure::require_positive_id(request.payload.chapter_id, "chapter_id")?;
            crate::VideoRecordApplication::new(state.database)
                .publish_chapter_prompts(user_id, request.payload)
                .await
                .map_err(a4n_worker_db_adapter::map_app_error)
        },
        unauthorized,
    )
    .await
}

pub(super) async fn prepare(State(state): State<WorkerState>, request: Request) -> Response {
    if !state.authorized(request.headers()) {
        return unauthorized();
    }
    let Json(request) =
        match Json::<WorkerEnvelope<PrepareVideoPromptContextInput<'static>>>::from_request(
            request, &state,
        )
        .await
        {
            Ok(request) => request,
            Err(error) => return error.into_response(),
        };
    let response = match prepare_context_request(&request) {
        Ok(prepared) => WorkerResponse::completed_for(&request, prepared),
        Err(error) => WorkerResponse::failed_for(&request, error.into()),
    };
    Json(response).into_response()
}

fn prepare_context_request(
    request: &WorkerEnvelope<PrepareVideoPromptContextInput<'_>>,
) -> Result<PreparedVideoPromptContext, WorkerFailure> {
    validate_preparation_request(
        request,
        VIDEO_PROMPT_PREPARE_CONTEXT_OPERATION,
        request.payload.project_id,
    )?;
    prepare_prompt_context(&request.payload).map_err(|error| match error {
        AppError::InvalidArgument(message) => WorkerFailure::invalid_request(message),
        AppError::ConfigError(message) => WorkerFailure::internal(message),
        error => WorkerFailure::internal(error.to_string()),
    })
}

async fn validate_segment_plan(State(state): State<WorkerState>, request: Request) -> Response {
    let request =
        match validation_request::<ValidateVideoSegmentPlanInput<'static>>(&state, request).await {
            Ok(request) => request,
            Err(response) => return response,
        };
    worker_command_response(
        true,
        request,
        |request| async move {
            validate_preparation_request(
                &request,
                VIDEO_PROMPT_VALIDATE_SEGMENT_PLAN_OPERATION,
                request.payload.project_id,
            )?;
            crate::validate_video_segment_plan(request.payload.validation)
                .map_err(a4n_worker_db_adapter::map_app_error)
        },
        unauthorized,
    )
    .await
}

async fn validate_output(State(state): State<WorkerState>, request: Request) -> Response {
    let request = match validation_request::<ValidateVideoPromptOutputInput<'static>>(
        &state, request,
    )
    .await
    {
        Ok(request) => request,
        Err(response) => return response,
    };
    worker_command_response(
        true,
        request,
        |request| async move {
            validate_preparation_request(
                &request,
                VIDEO_PROMPT_VALIDATE_OUTPUT_OPERATION,
                request.payload.project_id,
            )?;
            crate::prompt_output::validate_video_prompt_output(request.payload)
                .map_err(a4n_worker_db_adapter::map_app_error)
        },
        unauthorized,
    )
    .await
}

pub(super) async fn validation_request<T: DeserializeOwned>(
    state: &WorkerState,
    request: Request,
) -> Result<WorkerEnvelope<T>, Response> {
    if !state.authorized(request.headers()) {
        return Err(unauthorized());
    }
    let body = Bytes::from_request(request, state)
        .await
        .map_err(IntoResponse::into_response)?;
    // Reuse Value decoding for the canonical records and reject duplicate JSON keys.
    std::str::from_utf8(&body)
        .map_err(|error| error.to_string())
        .and_then(|body| {
            a4n_domain::json_contract::parse_strict_json_value(body)
                .and_then(serde_json::from_value)
                .map_err(|error| error.to_string())
        })
        .map_err(|error| (StatusCode::UNPROCESSABLE_ENTITY, error).into_response())
}

fn validate_preparation_request<T: serde::Serialize>(
    request: &WorkerEnvelope<T>,
    operation: &str,
    project_id: i64,
) -> Result<(), WorkerFailure> {
    validate_request(request, operation)?;
    validate_required_project_scope(request, project_id)?;
    request.principal.require_kind(
        WorkerPrincipalKind::Service,
        "仅允许 Host 准备视频提示词请求",
    )?;
    if request.principal.subject != "runtime" {
        return Err(WorkerFailure::unauthorized("Host service principal 无效"));
    }
    Ok(())
}

pub(super) fn prepare_prompt_context(
    input: &PrepareVideoPromptContextInput<'_>,
) -> Result<PreparedVideoPromptContext, AppError> {
    let parsed = serde_json::from_str::<Value>(&input.rendered_rules).map_err(|error| {
        AppError::ConfigError(format!(
            "视频 builder 规则模板必须渲染为合法 JSON 对象：{error}"
        ))
    })?;
    let rules = parsed.as_object().ok_or_else(|| {
        AppError::ConfigError("视频 builder 规则模板必须渲染为 JSON 对象".to_string())
    })?;
    let (instruction, payload) = match &input.context {
        VideoPromptContext::Segment {
            chapter_summary,
            style,
            shot,
            duration_secs,
            aspect_ratio,
        } => planning::segment_plan(
            rules,
            chapter_summary.as_deref(),
            style,
            shot,
            *duration_secs,
            aspect_ratio,
        ),
        VideoPromptContext::Frame { input, mode } => match mode {
            FramePromptMode::Boundary { current_frame } => {
                frame_prompts::boundary_frame(rules, input, current_frame)
            }
            FramePromptMode::FirstFrame => frame_prompts::first_frame(rules, input),
            FramePromptMode::Storyboard { current_frame } => {
                frame_prompts::storyboard_frame(rules, input, current_frame)
            }
        },
        VideoPromptContext::Final { input, mode } => final_video::final_video(rules, input, *mode),
    }?;
    Ok(PreparedVideoPromptContext {
        instruction,
        payload: compact_json_with_root_key_order(&payload, VIDEO_PAYLOAD_ROOT_KEY_ORDER)?,
    })
}

fn chapter_analysis_context(chapter_analysis: Option<&Value>) -> Option<Value> {
    let analysis = chapter_analysis?;
    let mut object = Map::new();
    if let Some(compressed) = analysis
        .get("summaries")
        .and_then(|v| v.get("compressed"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        object.insert(
            "compressed_summary".to_string(),
            Value::String(compressed.to_string()),
        );
    }
    if let Some(key_events) = analysis.get("key_events") {
        object.insert("key_events".to_string(), key_events.clone());
    }
    if let Some(metadata) = analysis.get("metadata") {
        object.insert("metadata".to_string(), metadata.clone());
    }
    if object.is_empty() {
        None
    } else {
        Some(Value::Object(object))
    }
}
