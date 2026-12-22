use a4n_canvas_record_worker_contract::{
    CanvasImportedMediaRegistration,
    media_node::{
        CanvasImportedMediaRecord, CreateImportedCanvasVideoInput, RegisterCanvasImportedMediaInput,
    },
};
use a4n_db::{
    DatabaseTransaction,
    canvas::{
        self, CanvasDbError, CanvasImageMediaAssetEnsureInput, CanvasVideoMediaAssetEnsureInput,
    },
    video::read_models::create_generated_video_record,
};
use a4n_domain::{
    EXTERNAL_IMPORT_MODEL,
    image::IMAGE_TYPE_CANVAS,
    media::{
        CreateGeneratedVideoRecordDraftInput, GeneratedImageRecord, GeneratedVideoRecord,
        MEDIA_ORIGIN_IMPORTED, MediaAssetRecord,
    },
    video_workflow::{VIDEO_TYPE_CANVAS, WORKFLOW_MODE_CANVAS_VIDEO},
    workflow::WORKFLOW_STATUS_COMPLETED,
};
use a4n_worker_db_adapter::{map_database_error, map_video_db_error};
use serde_json::Value;

use super::{CanvasRecordWorker, WorkerFailure};
use crate::canvas_db_error;

impl CanvasRecordWorker {
    pub(crate) async fn create_imported_video_record(
        &self,
        user_id: i64,
        input: CreateImportedCanvasVideoInput<'_>,
    ) -> Result<i64, WorkerFailure> {
        let tx = self
            .begin_canvas_artifact_write(user_id, input.project_id)
            .await?;
        let metadata = serde_json::json!({
            "canvas_import": {
                "external": true,
                "source_file_name": input.source_file_name,
                "source_extension": input.source_extension,
                "imported_at": input.imported_at,
            }
        });
        let video = create_generated_video_record(
            &tx,
            CreateGeneratedVideoRecordDraftInput {
                project_id: input.project_id,
                chapter_id: None,
                video_type: VIDEO_TYPE_CANVAS.into(),
                workflow_mode: Some(WORKFLOW_MODE_CANVAS_VIDEO.into()),
                prompt: input.source_file_name.into_owned(),
                negative_prompt: None,
                model: EXTERNAL_IMPORT_MODEL.into(),
                width: input.properties.width,
                height: input.properties.height,
                duration_secs: input.properties.duration_secs,
                fps: input.properties.fps,
                source_video_id: None,
                source_image_id: None,
                provider_job_id: None,
                metadata_json: Some(metadata),
            },
        )
        .await
        .map_err(map_video_db_error)?;
        tx.commit().await.map_err(map_database_error)?;
        Ok(video.id)
    }

    pub async fn register_imported_media(
        &self,
        user_id: i64,
        input: RegisterCanvasImportedMediaInput,
    ) -> Result<CanvasImportedMediaRegistration, WorkerFailure> {
        match input.record {
            CanvasImportedMediaRecord::Image(id) => {
                let tx = self
                    .begin_canvas_artifact_write(user_id, input.project_id)
                    .await?;
                let image = canvas_image_record(&tx, input.project_id, id).await?;
                if image.image_type != IMAGE_TYPE_CANVAS
                    || image
                        .metadata_json
                        .as_ref()
                        .and_then(|value| value.get("canvas_import"))
                        .and_then(Value::as_bool)
                        != Some(true)
                {
                    return Err(WorkerFailure::invalid_request("图片缺少画布导入身份"));
                }
                let result = register_canvas_image(&tx, image, None, MEDIA_ORIGIN_IMPORTED).await;
                finish_import_registration(tx, result).await
            }
            CanvasImportedMediaRecord::Video(id) => {
                let tx = self
                    .begin_canvas_artifact_write(user_id, input.project_id)
                    .await?;
                let video = canvas_video_record(&tx, input.project_id, id).await?;
                if video.video_type != VIDEO_TYPE_CANVAS
                    || video.workflow_mode.as_deref() != Some(WORKFLOW_MODE_CANVAS_VIDEO)
                    || video.model != EXTERNAL_IMPORT_MODEL
                    || video
                        .metadata_json
                        .as_ref()
                        .and_then(|value| value["canvas_import"]["external"].as_bool())
                        != Some(true)
                {
                    return Err(WorkerFailure::invalid_request("视频缺少画布导入身份"));
                }
                let result = register_canvas_video(&tx, video, None, MEDIA_ORIGIN_IMPORTED).await;
                finish_import_registration(tx, result).await
            }
            CanvasImportedMediaRecord::Audio(audio) => self
                .publish_imported_audio(user_id, input.project_id, audio)
                .await
                .map(|asset| Ok(asset.into())),
        }
    }
}

async fn finish_import_registration(
    tx: DatabaseTransaction,
    result: Result<MediaAssetRecord, CanvasDbError>,
) -> Result<CanvasImportedMediaRegistration, WorkerFailure> {
    let asset = match result {
        Ok(asset) => asset,
        Err(error) => {
            tx.rollback().await.map_err(map_database_error)?;
            // A confirmed rollback authorizes the Host to remove the upload.
            return Ok(Err(canvas_db_error(error).into()));
        }
    };
    tx.commit().await.map_err(map_database_error)?;
    Ok(Ok(asset.into()))
}

pub(super) async fn canvas_image_record(
    tx: &DatabaseTransaction,
    project_id: i64,
    id: i64,
) -> Result<GeneratedImageRecord, WorkerFailure> {
    let image = a4n_db::video::read_models::generated_image_by_id(tx, id)
        .await
        .map_err(map_database_error)?
        .ok_or_else(|| WorkerFailure::not_found(format!("画布图片不存在: {id}")))?;
    if image.project_id != project_id || image.chapter_id.is_some() {
        return Err(WorkerFailure::conflict("图片产物不属于当前独立画布"));
    }
    Ok(image)
}

pub(super) async fn canvas_video_record(
    tx: &DatabaseTransaction,
    project_id: i64,
    id: i64,
) -> Result<GeneratedVideoRecord, WorkerFailure> {
    let video = a4n_db::video::read_models::generated_video_by_id(tx, id)
        .await
        .map_err(map_database_error)?
        .ok_or_else(|| WorkerFailure::not_found(format!("画布视频不存在: {id}")))?;
    if video.project_id != project_id
        || video.chapter_id.is_some()
        || video.status != WORKFLOW_STATUS_COMPLETED
    {
        return Err(WorkerFailure::conflict(
            "视频产物不属于当前独立画布或尚未完成",
        ));
    }
    Ok(video)
}

pub(super) async fn register_canvas_image(
    tx: &DatabaseTransaction,
    image: GeneratedImageRecord,
    generation_spec_id: Option<i64>,
    origin: &str,
) -> Result<MediaAssetRecord, CanvasDbError> {
    canvas::ensure_canvas_image_media_asset_record(
        tx,
        CanvasImageMediaAssetEnsureInput {
            project_id: image.project_id,
            image,
            generation_spec_id,
            origin: origin.into(),
        },
    )
    .await
}

pub(super) async fn register_canvas_video(
    tx: &DatabaseTransaction,
    video: GeneratedVideoRecord,
    generation_spec_id: Option<i64>,
    origin: &str,
) -> Result<MediaAssetRecord, CanvasDbError> {
    canvas::ensure_canvas_video_media_asset_record(
        tx,
        CanvasVideoMediaAssetEnsureInput {
            project_id: video.project_id,
            video,
            generation_spec_id,
            origin: origin.into(),
        },
    )
    .await
}
