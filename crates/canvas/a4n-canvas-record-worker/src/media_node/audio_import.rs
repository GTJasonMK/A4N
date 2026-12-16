use a4n_canvas_contract::media_node::{CANVAS_AUDIO_STAGING_PREFIX, PreparedCanvasAudio};
use a4n_db::{
    TransactionTrait,
    cleanup_outbox::{
        FileArtifactCleanupPayload, lock_file_artifact_cleanup_reservation,
        reserve_file_artifact_cleanup,
    },
    media::{MediaDbError, create_media_asset_with_provenance_read_model},
};
use a4n_domain::{
    collaboration::ProjectAccessRole,
    media::{
        CreateMediaAssetRecordInput, MEDIA_KIND_AUDIO, MEDIA_ORIGIN_IMPORTED,
        MEDIA_STATUS_COMPLETED, MediaAssetRecord, MediaProvenanceRecordInput, canonical_audio_mime,
    },
};
use a4n_storage::{
    ProjectPaths, inspect_data_file_facts, promote_data_file, staged_media_destination,
};
use a4n_worker_db_adapter::map_database_error;
use serde_json::json;

use crate::{
    CanvasRecordWorker, WorkerFailure, artifact_checkpoint::require_canvas_artifact_write,
};

impl CanvasRecordWorker {
    pub(super) async fn publish_imported_audio(
        &self,
        user_id: i64,
        project_id: i64,
        audio: PreparedCanvasAudio,
    ) -> Result<MediaAssetRecord, WorkerFailure> {
        if !audio.duration_secs.is_finite() || audio.duration_secs <= 0.0 {
            return Err(WorkerFailure::invalid_request(
                "媒体 duration_secs 必须是正数",
            ));
        }
        self.state
            .verify_project_permission(project_id, user_id, ProjectAccessRole::Editor)
            .await?;
        let data_dir = &self.state.data_dir;
        let (mime_type, extension) =
            canonical_audio_mime(&audio.mime_type).map_err(WorkerFailure::invalid_request)?;
        let relative_path = staged_media_destination(
            data_dir,
            &ProjectPaths::new(data_dir, project_id).audio_dir(),
            &audio.staging_path,
            CANVAS_AUDIO_STAGING_PREFIX,
            extension,
        )
        .map_err(WorkerFailure::invalid_request)?;
        let db = self.state.database.connection();
        let cleanup_id = reserve_file_artifact_cleanup(
            db,
            format!("canvas-audio-publication:{relative_path}"),
            FileArtifactCleanupPayload::new(
                project_id,
                vec![audio.staging_path.clone(), relative_path.clone()],
            ),
        )
        .await
        .map_err(map_database_error)?;
        let tx = db.begin().await.map_err(map_database_error)?;
        lock_file_artifact_cleanup_reservation(&tx, cleanup_id)
            .await
            .map_err(map_database_error)?;
        require_canvas_artifact_write(&tx, user_id, project_id).await?;
        let (_, file_size, checksum) =
            inspect_data_file_facts(data_dir, &audio.staging_path, "画布音频")
                .map_err(WorkerFailure::invalid_request)?
                .ok_or_else(|| WorkerFailure::not_found("画布暂存音频不存在"))?;
        let asset = create_media_asset_with_provenance_read_model(
            &tx,
            CreateMediaAssetRecordInput {
                project_id,
                root_project_id: project_id,
                source_snapshot_id: None,
                source_chapter_id: None,
                source_snapshot_chapter_id: None,
                media_kind: MEDIA_KIND_AUDIO.into(),
                origin: MEDIA_ORIGIN_IMPORTED.into(),
                file_path: Some(relative_path.clone()),
                thumbnail_path: None,
                width: None,
                height: None,
                duration_secs: Some(audio.duration_secs),
                fps: None,
                file_size: Some(file_size),
                checksum: Some(checksum),
                status: MEDIA_STATUS_COMPLETED.into(),
                error_message: None,
                provenance: MediaProvenanceRecordInput {
                    generation_spec_id: None,
                    prompt_artifact_id: None,
                    provider_job_id: None,
                    source_media_asset_id: None,
                    source_external_path: Some(audio.file_name.clone()),
                    imported_from_user: true,
                    request_snapshot_json: Some(json!({
                        "source": "video_canvas",
                        "canvas_import": true,
                        "media_kind": MEDIA_KIND_AUDIO,
                        "file_name": audio.file_name,
                        "mime_type": mime_type,
                        "duration_secs": audio.duration_secs,
                        "imported_at": chrono::Utc::now().to_rfc3339(),
                    })),
                },
            },
        )
        .await
        .map_err(|error| match error {
            MediaDbError::InvalidArgument(message) => WorkerFailure::invalid_request(message),
            MediaDbError::NotFound(message) => WorkerFailure::not_found(message),
            MediaDbError::Database(error) => map_database_error(error),
        })?;
        promote_data_file(data_dir, &audio.staging_path, &relative_path, "画布音频")
            .map_err(WorkerFailure::invalid_request)?;
        tx.commit().await.map_err(map_database_error)?;
        Ok(asset)
    }
}
