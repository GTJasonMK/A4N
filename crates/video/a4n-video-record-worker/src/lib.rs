//! PostgreSQL-backed generated-video record read worker.

use std::{net::SocketAddr, sync::Arc};

use a4n_api_contract::video::{GeneratedVideoSummary, generated_video_summary as video_summary};
use a4n_db::DbHandle;
use a4n_domain::collaboration::ProjectAccessRole;
use a4n_video_host_contract::preparation::{
    PrepareChapterVideoInput, PrepareVideoFrameImageInput, ValidateChapterVideosInput,
    VideoPreparationPort,
};
use a4n_video_record_worker_contract::{
    ChapterVideosInput, LoadVideoSegmentPlanDraftInput, UpdateChapterVideoSegmentRecipeInput,
    UpdateVideoSegmentPlanInput, VIDEO_PROMPT_CAPABILITY, VIDEO_PROMPT_DRAFT_CAPABILITY,
    VIDEO_PROMPT_PREPARE_CHAPTER_OPERATION, VIDEO_PROMPT_PREPARE_FRAME_IMAGE_OPERATION,
    VIDEO_PROMPT_RECIPE_UPDATE_OPERATION, VIDEO_PROMPT_VALIDATE_BATCH_OPERATION,
    VIDEO_RECORD_CAPABILITY, VIDEO_RECORD_LIST_OPERATION, VIDEO_RECORD_MUTATION_CAPABILITY,
    VIDEO_RECORD_SELECT_SEGMENT_OPERATION, VIDEO_RECORD_WORKER_CONTRACT_VERSION,
    VIDEO_RECORD_WORKER_ID, VIDEO_TIMELINE_CAPABILITY, VideoSegmentSelectionInput,
    VideoSourceInput,
};
use a4n_worker_contract::WORKER_AUTH_HEADER;
use a4n_worker_contract::{
    WORKER_CAPABILITIES_PATH, WORKER_HEALTH_PATH, WORKER_SCHEMA_VERSION, WorkerCapabilities,
    WorkerCapability, WorkerEnvelope, WorkerFailure, WorkerHealth, WorkerHealthStatus,
    validate_optional_project_scope,
};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};

mod assembly;
mod chapter_generation;
mod final_prompt;
mod frame_generation;
pub mod model_request;
mod mutations;
mod prompt_context;
mod prompt_generation;
mod prompt_materials;
mod prompt_mutation;
mod prompt_optimization;
pub mod prompt_output;
mod prompts;
mod reads;
mod reference_media;
mod segment_plan;
mod timeline;
mod timeline_routes;

pub use self::prompt_context::prepare_prompt_context;
pub use self::segment_plan::{
    VideoSegmentPlanShotSource, VideoSegmentPlanValidation, reusable_segment_plan_from_row,
    validate_video_segment_plan, video_projection_from_shooting_script,
};
pub use self::timeline::PublishChapterVideoPromptsInput;

const WORKER_ADDR_ENV: &str = "A4N_VIDEO_RECORD_WORKER_ADDR";
const DATABASE_URL_ENV: &str = "A4N_DATABASE_URL";
const WORKER_TOKEN_ENV: &str = "A4N_VIDEO_RECORD_WORKER_TOKEN";
const DEFAULT_ADDR: &str = "127.0.0.1:47675";

#[derive(Clone)]
pub struct VideoRecordWorker {
    state: WorkerState,
}

pub struct VideoRecordApplication {
    database: DbHandle,
}

impl VideoRecordApplication {
    pub fn new(database: DbHandle) -> Self {
        Self { database }
    }
}

#[derive(Clone)]
struct WorkerState {
    database: DbHandle,
    worker_id: Arc<str>,
    auth_token: Arc<str>,
}

impl VideoRecordWorker {
    pub fn new(
        database: a4n_db::DatabaseConnection,
        worker_id: impl Into<String>,
        auth_token: impl Into<String>,
    ) -> Self {
        Self::new_with_handle(DbHandle::new(Arc::new(database)), worker_id, auth_token)
    }

    pub fn new_with_handle(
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
            .route(
                "/v1/commands/video.record.list_by_chapter",
                post(list_by_chapter),
            )
            .route(
                "/v1/commands/video.record.select_segment",
                post(select_segment),
            )
            .route(
                "/v1/commands/video.prompt.draft.load",
                post(load_video_segment_plan_draft),
            )
            .route(
                "/v1/commands/video.prompt.draft.update",
                post(update_video_segment_plan_draft_recipe),
            )
            .route(
                "/v1/commands/video.prompt.recipe.update",
                post(update_chapter_video_segment_recipe),
            )
            .route(
                "/v1/commands/video.segment_plan.update",
                post(update_chapter_video_segment_plan).layer(
                    axum::extract::DefaultBodyLimit::max(
                        a4n_api_contract::video::VIDEO_GENERATION_BODY_LIMIT_BYTES + 4 * 1024,
                    ),
                ),
            )
            .route(
                "/v1/commands/video.prompt.list_by_chapter",
                post(list_prompts),
            )
            .route(
                "/v1/commands/video.prompt.validate_source",
                post(validate_source),
            )
            .route(
                "/v1/commands/video.prompt.prepare_chapter",
                post(prepare_chapter_video),
            )
            .route(
                "/v1/commands/video.prompt.prepare_frame_image",
                post(prepare_frame_image),
            )
            .route(
                "/v1/commands/video.prompt.validate_batch",
                post(validate_chapter_videos),
            )
            .merge(timeline_routes::routes())
            .merge(assembly::routes())
            .merge(prompt_context::routes())
            .merge(prompt_mutation::routes())
            .merge(reference_media::routes())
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
    let database = DbHandle::connect_default(database_url).await?;
    VideoRecordWorker::new_with_handle(database, VIDEO_RECORD_WORKER_ID, auth_token)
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
                name: VIDEO_RECORD_CAPABILITY.into(),
                version: VIDEO_RECORD_WORKER_CONTRACT_VERSION.into(),
                enabled: true,
            },
            WorkerCapability {
                name: VIDEO_PROMPT_CAPABILITY.into(),
                version: VIDEO_RECORD_WORKER_CONTRACT_VERSION.into(),
                enabled: true,
            },
            WorkerCapability {
                name: VIDEO_RECORD_MUTATION_CAPABILITY.into(),
                version: VIDEO_RECORD_WORKER_CONTRACT_VERSION.into(),
                enabled: true,
            },
            WorkerCapability {
                name: VIDEO_PROMPT_DRAFT_CAPABILITY.into(),
                version: VIDEO_RECORD_WORKER_CONTRACT_VERSION.into(),
                enabled: true,
            },
            WorkerCapability {
                name: VIDEO_TIMELINE_CAPABILITY.into(),
                version: VIDEO_RECORD_WORKER_CONTRACT_VERSION.into(),
                enabled: true,
            },
        ],
    })
    .into_response()
}

async fn list_by_chapter(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<ChapterVideosInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| {
        state.list_by_chapter(request)
    })
    .await
}

async fn select_segment(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<VideoSegmentSelectionInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| {
        state.select_segment(request)
    })
    .await
}

async fn load_video_segment_plan_draft(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<LoadVideoSegmentPlanDraftInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| {
        state.load_video_segment_plan_draft(request)
    })
    .await
}

async fn update_video_segment_plan_draft_recipe(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<
        WorkerEnvelope<a4n_video_record_worker_contract::UpdateVideoSegmentPlanDraftRecipeInput>,
    >,
) -> Response {
    command_response(&state, &headers, request, |request| {
        state.update_video_segment_plan_draft_recipe(request)
    })
    .await
}

async fn list_prompts(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<ChapterVideosInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| {
        state.list_prompts(request)
    })
    .await
}

async fn prepare_chapter_video(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<PrepareChapterVideoInput>>,
) -> Response {
    let database = &state.database;
    command_response(&state, &headers, request, |request| async move {
        validate_request(&request, VIDEO_PROMPT_PREPARE_CHAPTER_OPERATION)?;
        validate_required_project_scope(&request, request.payload.project_id)?;
        let user_id = request.principal.require_user_id()?;
        VideoRecordApplication::new(database.clone())
            .prepare_chapter_video(user_id, request.payload)
            .await
            .map_err(a4n_worker_db_adapter::map_app_error)
    })
    .await
}

async fn prepare_frame_image(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<PrepareVideoFrameImageInput>>,
) -> Response {
    let database = &state.database;
    command_response(&state, &headers, request, |request| async move {
        validate_request(&request, VIDEO_PROMPT_PREPARE_FRAME_IMAGE_OPERATION)?;
        validate_required_project_scope(&request, request.payload.project_id)?;
        let user_id = request.principal.require_user_id()?;
        VideoRecordApplication::new(database.clone())
            .prepare_frame_image(user_id, request.payload)
            .await
            .map_err(a4n_worker_db_adapter::map_app_error)
    })
    .await
}

async fn validate_chapter_videos(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<ValidateChapterVideosInput>>,
) -> Response {
    let database = &state.database;
    command_response(&state, &headers, request, |request| async move {
        validate_request(&request, VIDEO_PROMPT_VALIDATE_BATCH_OPERATION)?;
        validate_required_project_scope(&request, request.payload.project_id)?;
        let user_id = request.principal.require_user_id()?;
        VideoRecordApplication::new(database.clone())
            .validate_chapter_videos(user_id, request.payload)
            .await
            .map_err(a4n_worker_db_adapter::map_app_error)
    })
    .await
}

async fn validate_source(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<VideoSourceInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| {
        state.validate_source(request)
    })
    .await
}

async fn update_chapter_video_segment_plan(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<UpdateVideoSegmentPlanInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| {
        state.update_chapter_video_segment_plan(request)
    })
    .await
}

async fn update_chapter_video_segment_recipe(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<UpdateChapterVideoSegmentRecipeInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| {
        state.update_chapter_video_segment_recipe(request)
    })
    .await
}

async fn command_response<T, O, F, Fut>(
    state: &WorkerState,
    headers: &HeaderMap,
    request: WorkerEnvelope<T>,
    command: F,
) -> Response
where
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

async fn verify_project_permission(
    database: &DbHandle,
    project_id: i64,
    user_id: i64,
    role: ProjectAccessRole,
) -> Result<(), WorkerFailure> {
    a4n_db::collaboration::verify_project_permission(
        database.connection(),
        project_id,
        user_id,
        role,
    )
    .await
    .map(|_| ())
    .map_err(a4n_worker_db_adapter::map_collaboration_db_error)
}

fn validate_request<T: serde::Serialize>(
    request: &WorkerEnvelope<T>,
    operation: &str,
) -> Result<(), WorkerFailure> {
    request.validate_worker_command(operation, VIDEO_RECORD_WORKER_ID, "video record worker")
}

fn validate_required_project_scope<T>(
    request: &WorkerEnvelope<T>,
    project_id: i64,
) -> Result<(), WorkerFailure> {
    request
        .require_project_scope_with_message(
            project_id,
            "worker scope project_id 与资源 project_id 不一致或无效",
        )
        .map(|_| ())
}

async fn validate_video_source(
    database: &DbHandle,
    project_id: i64,
    chapter_id: i64,
    operation: &str,
    writable: bool,
) -> Result<String, WorkerFailure> {
    a4n_db::video::chapter_video_source(
        database.connection(),
        project_id,
        chapter_id,
        operation,
        writable,
    )
    .await
    .map(|chapter| chapter.content)
    .map_err(video_error)
}

#[cfg(test)]
mod tests;

use a4n_worker_db_adapter::map_video_db_error as video_error;

fn unauthorized() -> Response {
    StatusCode::UNAUTHORIZED.into_response()
}
