use a4n_api_contract::video::{GeneratedVideoSummary, generated_video_summary};
use a4n_artifact_media_contract::video::*;
use a4n_db::video::read_models;
use a4n_domain::collaboration::ProjectAccessRole::Editor;
use a4n_domain::media::{GeneratedVideoRecord, UpdateGeneratedVideoRecordInput};
use a4n_worker_contract::{WorkerFailure, validate_optional_project_scope};
use a4n_worker_db_adapter::{map_app_error, map_collaboration_db_error, map_database_error};

use super::*;

mod trim;

pub(super) fn routes() -> Router<WorkerState> {
    Router::new()
        .route(
            &format!("/v1/commands/{VIDEO_PLAYBACK_OPERATION}"),
            post(playback),
        )
        .route(
            &format!("/v1/commands/{VIDEO_UPDATE_OPERATION}"),
            post(update),
        )
        .route(
            &format!("/v1/commands/{VIDEO_REFERENCE_IMAGES_OPERATION}"),
            post(reference_images),
        )
        .route(
            &format!("/v1/commands/{VIDEO_PREPARE_TRIM_OPERATION}"),
            post(trim::prepare_trim),
        )
        .route(
            &format!("/v1/commands/{VIDEO_CREATE_TRIMMED_OPERATION}"),
            post(trim::create_trimmed_record),
        )
}

async fn playback(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<VideoIdInput>>,
) -> Response {
    let authorized = authorized(&state, &headers);
    a4n_worker_runtime::worker_command_response(
        authorized,
        request,
        |request| async move {
            let user_id = command_user(&request, VIDEO_PLAYBACK_OPERATION)?;
            let video = state
                .video_for_editor(user_id, request.project_id, request.payload.video_id)
                .await?;
            Ok(generated_video_summary(&video))
        },
        unauthorized,
    )
    .await
}

async fn update(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<VideoUpdateInput>>,
) -> Response {
    let authorized = authorized(&state, &headers);
    a4n_worker_runtime::worker_command_response(
        authorized,
        request,
        |request| async move {
            let user_id = command_user(&request, VIDEO_UPDATE_OPERATION)?;
            state
                .update_video(user_id, request.project_id, request.payload)
                .await
        },
        unauthorized,
    )
    .await
}

async fn reference_images(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<VideoReferenceImagesInput>>,
) -> Response {
    let authorized = authorized(&state, &headers);
    a4n_worker_runtime::worker_command_response(
        authorized,
        request,
        |request| async move {
            let user_id = command_user(&request, VIDEO_REFERENCE_IMAGES_OPERATION)?;
            request.require_project_scope(request.payload.project_id)?;
            let input = request.payload;
            if let Some(chapter_id) = input.chapter_id {
                WorkerFailure::require_positive_id(chapter_id, "chapter_id")?;
            }
            let images = read_models::video_reference_images_for_editor(
                state.db.executor(),
                user_id,
                input.project_id,
                input.chapter_id,
                input.reference_image_ids_json.as_ref(),
            )
            .await
            .map_err(map_app_error)?;
            Ok(images
                .iter()
                .map(generated_image_summary)
                .collect::<Vec<_>>())
        },
        unauthorized,
    )
    .await
}

fn unauthorized() -> Response {
    StatusCode::UNAUTHORIZED.into_response()
}

fn command_user<T: serde::Serialize>(
    request: &WorkerEnvelope<T>,
    operation: &str,
) -> Result<i64, WorkerFailure> {
    request.validate_worker_command(
        operation,
        ARTIFACT_MEDIA_WORKER_ID,
        "artifact media worker",
    )?;
    request.principal.require_user_id()
}

impl WorkerState {
    async fn video_for_editor(
        &self,
        user_id: i64,
        scope: Option<i64>,
        video_id: i64,
    ) -> Result<GeneratedVideoRecord, WorkerFailure> {
        let video_id = WorkerFailure::require_positive_id(video_id, "video_id")?;
        let db = self.db.connection();
        let video = read_models::generated_video_by_id(db, video_id)
            .await
            .map_err(map_database_error)?
            .ok_or_else(|| WorkerFailure::not_found("视频不存在"))?;
        validate_optional_project_scope(scope, video.project_id)?;
        a4n_db::collaboration::verify_project_permission(db, video.project_id, user_id, Editor)
            .await
            .map_err(map_collaboration_db_error)?;
        Ok(video)
    }

    async fn update_video(
        &self,
        user_id: i64,
        scope: Option<i64>,
        input: VideoUpdateInput,
    ) -> Result<GeneratedVideoSummary, WorkerFailure> {
        if input.input.is_empty() {
            return Err(WorkerFailure::invalid_request("视频更新内容不能为空"));
        }
        self.video_for_editor(user_id, scope, input.video_id)
            .await?;
        let clear_negative_prompt = matches!(input.input.negative_prompt, Some(None));
        let updated = read_models::update_generated_video_record(
            self.db.connection(),
            input.video_id,
            UpdateGeneratedVideoRecordInput {
                prompt: input.input.prompt,
                negative_prompt: input.input.negative_prompt.flatten(),
                clear_negative_prompt,
                metadata_json: None,
                clear_metadata_json: false,
                is_favorite: input.input.is_favorite,
                expected_updated_at: Some(input.input.expected_updated_at),
            },
        )
        .await
        .map_err(|error| map_app_error(error.into()))?;
        Ok(generated_video_summary(&updated))
    }
}
