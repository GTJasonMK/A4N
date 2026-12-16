use a4n_api_contract::galgame::{
    BindGalgameMediaInput, GalgameMediaBindingSummary, UnbindGalgameMediaInput,
};
use a4n_db::cleanup_outbox::{
    FileArtifactCleanupPayload, lock_file_artifact_cleanup_reservation,
    reserve_file_artifact_cleanup,
};
use a4n_db::{TransactionTrait, galgame, media};
use a4n_domain::{
    collaboration::ProjectAccessRole,
    galgame::{GalgameMediaRole, GalgameMediaTargetKind},
    media::{
        CreateMediaAssetRecordInput, MEDIA_KIND_AUDIO, MEDIA_ORIGIN_IMPORTED,
        MEDIA_STATUS_COMPLETED, MediaProvenanceRecordInput, canonical_audio_mime,
        galgame_media_binding_required_media_kind,
    },
};
use a4n_error::AppError;
use a4n_galgame_core::{errors::galgame_media_record_error, script::galgame_media_binding_summary};
use a4n_galgame_host_contract::records::{GALGAME_AUDIO_STAGING_PREFIX, PreparedGalgameAudio};
use a4n_storage::{
    ProjectPaths, inspect_data_file_facts, promote_data_file, staged_media_destination,
};
use serde_json::json;

use crate::GalgameRecordWorker;

const LINE_TARGET: &str = GalgameMediaTargetKind::GalgameLine.as_str();

impl GalgameRecordWorker {
    pub(super) async fn bind_media(
        &self,
        user_id: i64,
        project_id: i64,
        input: BindGalgameMediaInput,
    ) -> Result<GalgameMediaBindingSummary, AppError> {
        ensure_media_scope(project_id, input.project_id)?;
        self.verify_project_access(user_id, project_id, ProjectAccessRole::Editor)
            .await?;
        let required_kind = binding_media_kind(input.target_kind, input.role)?;
        let result = galgame::bind_galgame_media_records(
            self.database.executor(),
            project_id,
            input.media_asset_id,
            input.target_kind.as_str(),
            input.target_id,
            input.role.as_str(),
            required_kind,
        )
        .await
        .map_err(galgame_media_record_error)?;
        galgame_media_binding_summary(result.binding, result.asset)
    }

    pub(super) async fn unbind_media(
        &self,
        user_id: i64,
        project_id: i64,
        input: UnbindGalgameMediaInput,
    ) -> Result<u64, AppError> {
        ensure_media_scope(project_id, input.project_id)?;
        self.verify_project_access(user_id, project_id, ProjectAccessRole::Editor)
            .await?;
        binding_media_kind(input.target_kind, input.role)?;
        galgame::unbind_galgame_media_records(
            self.database.executor(),
            project_id,
            input.target_kind.as_str(),
            input.target_id,
            input.role.as_str(),
            input.media_asset_id,
        )
        .await
        .map_err(galgame_media_record_error)
    }

    pub(super) async fn check_audio_target(
        &self,
        user_id: i64,
        project_id: i64,
        line_id: i64,
    ) -> Result<(), AppError> {
        self.verify_project_access(user_id, project_id, ProjectAccessRole::Editor)
            .await?;
        galgame::galgame_media_target_context(
            self.database.executor(),
            project_id,
            LINE_TARGET,
            line_id,
        )
        .await
        .map_err(galgame_media_record_error)?;
        Ok(())
    }

    pub(super) async fn import_audio(
        &self,
        user_id: i64,
        project_id: i64,
        input: PreparedGalgameAudio,
    ) -> Result<GalgameMediaBindingSummary, AppError> {
        if !input.duration_secs.is_finite() || input.duration_secs <= 0.0 {
            return Err(AppError::InvalidArgument(
                "媒体 duration_secs 必须是正数".into(),
            ));
        }
        let db = self.database.executor();
        self.verify_project_access(user_id, project_id, ProjectAccessRole::Editor)
            .await?;
        let (_, extension) =
            canonical_audio_mime(&input.mime_type).map_err(AppError::InvalidArgument)?;
        if !matches!(extension, "mp3" | "wav" | "ogg") {
            return Err(AppError::InvalidArgument("Galgame 音频格式不支持".into()));
        }
        let relative_path = staged_media_destination(
            &self.data_dir,
            &ProjectPaths::new(&self.data_dir, project_id).audio_dir(),
            &input.staging_path,
            GALGAME_AUDIO_STAGING_PREFIX,
            extension,
        )
        .map_err(AppError::InvalidArgument)?;
        let cleanup_id = reserve_file_artifact_cleanup(
            self.database.connection(),
            format!("galgame-audio-publication:{relative_path}"),
            FileArtifactCleanupPayload::new(
                project_id,
                vec![input.staging_path.clone(), relative_path.clone()],
            ),
        )
        .await?;
        let tx = db.begin().await?;
        lock_file_artifact_cleanup_reservation(&tx, cleanup_id).await?;
        a4n_db::collaboration::verify_project_permission(
            &tx,
            project_id,
            user_id,
            ProjectAccessRole::Editor,
        )
        .await?;
        a4n_db::generation::require_project_owner_lifecycle_active_for_update(&tx, project_id)
            .await
            .map_err(a4n_db::workflow::WorkflowWriteError::from)?;
        let target = galgame::galgame_media_target_context(
            &tx,
            project_id,
            LINE_TARGET,
            input.target_line_id,
        )
        .await
        .map_err(galgame_media_record_error)?;
        let (_, file_size, checksum) =
            inspect_data_file_facts(&self.data_dir, &input.staging_path, "Galgame 音频")
                .map_err(AppError::InvalidArgument)?
                .ok_or_else(|| AppError::NotFound("Galgame 暂存音频不存在".into()))?;
        let asset = media::create_media_asset_with_provenance_read_model(
            &tx,
            CreateMediaAssetRecordInput {
                project_id,
                root_project_id: target.root_project_id,
                source_snapshot_id: Some(target.source_snapshot_id),
                source_chapter_id: Some(target.source_chapter_id),
                source_snapshot_chapter_id: Some(target.source_snapshot_chapter_id),
                media_kind: MEDIA_KIND_AUDIO.into(),
                origin: MEDIA_ORIGIN_IMPORTED.into(),
                file_path: Some(relative_path.clone()),
                thumbnail_path: None,
                width: None,
                height: None,
                duration_secs: Some(input.duration_secs),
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
                    source_external_path: Some(input.file_name.clone()),
                    imported_from_user: true,
                    request_snapshot_json: Some(json!({
                        "source": "galgame_audio_import",
                        "media_kind": MEDIA_KIND_AUDIO,
                        "target_line_id": input.target_line_id,
                        "role": input.role,
                        "file_name": input.file_name,
                        "mime_type": input.mime_type,
                        "file_size": file_size,
                        "duration_secs": input.duration_secs,
                        "imported_at": chrono::Utc::now().to_rfc3339(),
                    })),
                },
            },
        )
        .await
        .map_err(media_record_error)?;
        let binding = galgame::bind_galgame_media_records(
            &tx,
            project_id,
            asset.id,
            LINE_TARGET,
            input.target_line_id,
            input.role.as_str(),
            MEDIA_KIND_AUDIO,
        )
        .await
        .map_err(galgame_media_record_error)?;
        let summary = galgame_media_binding_summary(binding.binding, binding.asset)?;
        // The Host only cleans the staging name. A lost commit response must leave the file intact.
        promote_data_file(
            &self.data_dir,
            &input.staging_path,
            &relative_path,
            "Galgame 音频",
        )
        .map_err(AppError::InvalidArgument)?;
        tx.commit().await?;
        Ok(summary)
    }
}

fn ensure_media_scope(expected: i64, actual: i64) -> Result<(), AppError> {
    if expected != actual {
        return Err(AppError::InvalidArgument(
            "媒体项目与 Galgame Worker 作用域不同".into(),
        ));
    }
    Ok(())
}

fn binding_media_kind(
    target: GalgameMediaTargetKind,
    role: GalgameMediaRole,
) -> Result<&'static str, AppError> {
    galgame_media_binding_required_media_kind(target.as_str(), role.as_str()).ok_or_else(|| {
        AppError::InvalidArgument(format!("Galgame 媒体绑定目标/角色无效: {target} / {role}"))
    })
}

pub(super) fn media_record_error(error: media::MediaDbError) -> AppError {
    match error {
        media::MediaDbError::InvalidArgument(message) => AppError::InvalidArgument(message),
        media::MediaDbError::NotFound(message) => AppError::NotFound(message),
        media::MediaDbError::Database(error) => AppError::database(error),
    }
}
