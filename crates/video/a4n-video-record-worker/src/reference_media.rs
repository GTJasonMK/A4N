use a4n_db::{
    DbExecutor, TransactionTrait,
    video::{self, VideoDbError, read_models},
};
use a4n_domain::{
    EXTERNAL_IMPORT_MODEL, VideoAspectRatio, collaboration::ProjectAccessRole,
    media::CreateGeneratedVideoRecordDraftInput, source_text_hash,
    video_workflow::VIDEO_TYPE_REFERENCE_MEDIA,
};
use a4n_error::AppError;
use a4n_video_contract::{
    VideoReferenceMediaRecipeV1, VideoSegmentWorkflowModeV1, resolve_video_segment_number,
    video_segment_execution_identity, video_segment_recipe_from_metadata,
};
use a4n_video_host_contract::{
    VideoProviderValidationMode,
    preparation::{
        PrepareReferenceMediaVideoInput, PreparedReferenceMediaVideo, ReferenceMediaVideoTarget,
    },
};
use a4n_video_record_worker_contract::{
    CreateImportedReferenceMediaVideoInput, VIDEO_REFERENCE_MEDIA_IMPORT_OPERATION,
    VIDEO_REFERENCE_MEDIA_PREPARE_OPERATION,
};
use a4n_worker_db_adapter::map_app_error;
use axum::{Json, Router, extract::State, http::HeaderMap, response::Response, routing::post};
use serde_json::json;

use crate::{
    VideoRecordApplication, WorkerEnvelope, WorkerState, command_response, validate_request,
    validate_required_project_scope,
};

pub(super) fn routes() -> Router<WorkerState> {
    Router::new()
        .route("/v1/commands/video.reference_media.prepare", post(prepare))
        .route("/v1/commands/video.reference_media.import", post(import))
}

async fn prepare(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<PrepareReferenceMediaVideoInput<'static>>>,
) -> Response {
    let database = &state.database;
    command_response(&state, &headers, request, |request| async move {
        validate_request(&request, VIDEO_REFERENCE_MEDIA_PREPARE_OPERATION)?;
        validate_required_project_scope(&request, request.payload.target.project_id)?;
        let user_id = request.principal.require_user_id()?;
        VideoRecordApplication::new(database.clone())
            .prepare_reference_media(user_id, request.payload)
            .await
            .map_err(map_app_error)
    })
    .await
}

async fn import(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<CreateImportedReferenceMediaVideoInput<'static>>>,
) -> Response {
    let database = &state.database;
    command_response(&state, &headers, request, |request| async move {
        validate_request(&request, VIDEO_REFERENCE_MEDIA_IMPORT_OPERATION)?;
        validate_required_project_scope(&request, request.payload.target.project_id)?;
        let user_id = request.principal.require_user_id()?;
        VideoRecordApplication::new(database.clone())
            .create_imported_reference_media(user_id, request.payload)
            .await
            .map_err(map_app_error)
    })
    .await
}

impl VideoRecordApplication {
    pub(super) async fn prepare_reference_media(
        &self,
        user_id: i64,
        input: PrepareReferenceMediaVideoInput<'_>,
    ) -> Result<PreparedReferenceMediaVideo, AppError> {
        self.verify_editor(input.target.project_id, user_id).await?;
        let (operation, writable) = match input.mode {
            VideoProviderValidationMode::Generate => ("生成参考媒体视频", true),
            VideoProviderValidationMode::Preview => ("预览参考媒体视频请求", false),
        };
        resolve_target(self.database.executor(), &input.target, operation, writable).await
    }

    async fn create_imported_reference_media(
        &self,
        user_id: i64,
        input: CreateImportedReferenceMediaVideoInput<'_>,
    ) -> Result<i64, AppError> {
        let target = input.target;
        let tx = self.database.connection().begin().await?;
        a4n_db::collaboration::verify_project_permission(
            &tx,
            target.project_id,
            user_id,
            ProjectAccessRole::Editor,
        )
        .await?;
        a4n_db::generation::require_project_owner_lifecycle_active_for_update(
            &tx,
            target.project_id,
        )
        .await
        .map_err(VideoDbError::from)?;
        let prepared = resolve_target(&tx, &target, "导入参考媒体视频", true).await?;
        if prepared.media.prompt.is_empty() {
            return Err(AppError::InvalidArgument(
                "当前片段参考媒体提示词不能为空".into(),
            ));
        }
        validate_import_options(prepared.duration_secs, &prepared.aspect_ratio)?;
        let video = read_models::create_generated_video_record(
            &tx,
            CreateGeneratedVideoRecordDraftInput {
                project_id: target.project_id,
                chapter_id: Some(target.chapter_id),
                video_type: VIDEO_TYPE_REFERENCE_MEDIA.into(),
                workflow_mode: Some(VideoSegmentWorkflowModeV1::ReferenceMedia.as_str().into()),
                prompt: prepared.media.prompt,
                negative_prompt: None,
                model: EXTERNAL_IMPORT_MODEL.into(),
                width: input.properties.width,
                height: input.properties.height,
                duration_secs: input.properties.duration_secs,
                fps: input.properties.fps,
                source_video_id: None,
                source_image_id: None,
                provider_job_id: None,
                metadata_json: Some(json!({
                    "segment_plan_prompt_id": target.segment_plan_prompt_id,
                    "shot_number": prepared.segment_number,
                    "video_execution_identity": prepared.video_execution_identity,
                    "provider_backend": "external-import",
                    "reference_media": {
                        "functionMode": "omni_reference",
                        "aspect_ratio": prepared.aspect_ratio,
                    },
                    "import": {
                        "external": true,
                        "source_file_name": input.source_file_name,
                        "source_extension": input.source_extension,
                        "imported_at": input.imported_at,
                    }
                })),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(video.id)
    }
}

async fn resolve_target(
    db: &impl DbExecutor,
    target: &ReferenceMediaVideoTarget<'_>,
    operation: &str,
    writable: bool,
) -> Result<PreparedReferenceMediaVideo, AppError> {
    let source = video::chapter_video_source(
        db,
        target.project_id,
        target.chapter_id,
        operation,
        writable,
    )
    .await?;
    let plan_id = target.segment_plan_prompt_id;
    let plan = read_models::chapter_video_prompt_by_id(db, plan_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("视频提示词 #{plan_id} 不存在")))?;
    read_models::validate_current_shared_segment_plan(
        db,
        &plan,
        target.project_id,
        target.chapter_id,
        &source_text_hash(&source.content),
    )
    .await?;
    let plan = read_models::with_video_plan_source_sync(db, plan).await?;
    let metadata = plan.metadata_json.as_ref();
    let target_key = (target.source_shot_id.as_ref(), target.segment_index_in_shot);
    let segment_number = resolve_video_segment_number(metadata, target_key.0, target_key.1)
        .map_err(AppError::InvalidArgument)?;
    let mut recipe = video_segment_recipe_from_metadata(metadata, segment_number)
        .map_err(AppError::InvalidArgument)?
        .ok_or_else(|| {
            AppError::InvalidArgument(format!("当前规划缺少片段 {segment_number} 的执行方案"))
        })?;
    if recipe.workflow_mode != VideoSegmentWorkflowModeV1::ReferenceMedia {
        return Err(AppError::InvalidArgument(format!(
            "片段 {segment_number} 当前未选择参考媒体方案"
        )));
    }
    let plan_identity = metadata
        .and_then(|value| value.get("video_execution_identity"))
        .cloned()
        .ok_or_else(|| AppError::InvalidArgument("当前片段规划缺少执行身份".into()))?;
    let video_execution_identity =
        video_segment_execution_identity(plan_identity, plan.id, &recipe, target_key)
            .map_err(AppError::InvalidArgument)?;
    let mut media = recipe.reference_media.take().ok_or_else(|| {
        AppError::InvalidArgument(format!(
            "片段 {segment_number} 尚未保存参考媒体提示词和媒体槽"
        ))
    })?;
    media.prompt = render_reference_media_prompt(&media);
    Ok(PreparedReferenceMediaVideo {
        segment_number,
        video_execution_identity,
        duration_secs: recipe.duration_secs,
        aspect_ratio: recipe.aspect_ratio,
        media,
    })
}

fn validate_import_options(duration_secs: i32, aspect_ratio: &str) -> Result<(), AppError> {
    if !(1..=60).contains(&duration_secs) {
        return Err(AppError::InvalidArgument(
            "参考媒体视频时长必须在 1 到 60 秒之间".into(),
        ));
    }
    aspect_ratio.parse::<VideoAspectRatio>().map_err(|_| {
        AppError::InvalidArgument(format!(
            "参考媒体视频模式不支持画幅 {aspect_ratio}，请选择 {}",
            VideoAspectRatio::supported_values()
        ))
    })?;
    Ok(())
}

fn render_reference_media_prompt(recipe: &VideoReferenceMediaRecipeV1) -> String {
    let mut lines = Vec::new();
    for (prefix, rows) in [
        ("image_file", recipe.image_rows.as_slice()),
        ("video_file", recipe.video_rows.as_slice()),
        ("audio_file", recipe.audio_rows.as_slice()),
    ] {
        lines.extend(
            rows.iter()
                .enumerate()
                .map(|(index, row)| format!("- @{prefix}_{}：{}", index + 1, row.usage.trim())),
        );
    }
    let base = recipe.prompt.trim();
    if lines.is_empty() {
        return base.to_string();
    }
    if base.is_empty() {
        format!("参考媒体绑定：\n{}", lines.join("\n"))
    } else {
        format!("{base}\n\n参考媒体绑定：\n{}", lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imported_reference_media_requires_a_supported_duration_and_aspect_ratio() {
        assert!(validate_import_options(8, "16:9").is_ok());
        assert!(validate_import_options(0, "16:9").is_err());
        assert!(validate_import_options(8, " 16:9 ").is_err());
        assert!(validate_import_options(8, "2:1").is_err());
    }
}
