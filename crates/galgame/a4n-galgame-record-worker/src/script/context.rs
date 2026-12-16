use a4n_db::project::ProjectFamilyContext;
use a4n_domain::galgame::{
    GalgameLinePresentationDocumentV3, GalgameLineRecord, GalgameSceneRecord,
};
use a4n_error::AppError;
use a4n_galgame_core::rules::validate_positive_id;

use crate::GalgameRecordWorker;

use super::errors::{galgame_context_record_error, galgame_project_record_error};

impl GalgameRecordWorker {
    pub(super) async fn load_galgame_context(
        &self,
        project_id: i64,
    ) -> Result<ProjectFamilyContext, AppError> {
        a4n_galgame_core::script::load_galgame_context(self.database.executor(), project_id).await
    }

    pub(super) async fn load_scene_in_project(
        &self,
        project_id: i64,
        scene_id: i64,
    ) -> Result<GalgameSceneRecord, AppError> {
        validate_positive_id(project_id, "project_id")?;
        validate_positive_id(scene_id, "scene_id")?;
        a4n_db::galgame::galgame_scene_in_project_record(
            self.database.executor(),
            project_id,
            scene_id,
        )
        .await
        .map_err(galgame_project_record_error)
    }

    pub(super) async fn load_line_in_project(
        &self,
        project_id: i64,
        line_id: i64,
    ) -> Result<GalgameLineRecord, AppError> {
        validate_positive_id(project_id, "project_id")?;
        validate_positive_id(line_id, "line_id")?;
        a4n_db::galgame::galgame_line_in_project_record(
            self.database.executor(),
            project_id,
            line_id,
        )
        .await
        .map_err(galgame_project_record_error)
    }

    pub(super) async fn validate_speaker_profile(
        &self,
        context: &ProjectFamilyContext,
        speaker_profile_id: i64,
    ) -> Result<(), AppError> {
        validate_positive_id(speaker_profile_id, "speaker_profile_id")?;
        a4n_db::galgame::validate_galgame_speaker_profile_in_root_project(
            self.database.executor(),
            context.root_project.id,
            speaker_profile_id,
        )
        .await
        .map_err(galgame_context_record_error)
    }

    pub(super) async fn validate_text_anchor(
        &self,
        context: &ProjectFamilyContext,
        text_anchor_id: i64,
        expected_source_snapshot_chapter_id: Option<i64>,
    ) -> Result<(), AppError> {
        validate_positive_id(text_anchor_id, "text_anchor_id")?;
        a4n_db::galgame::validate_galgame_text_anchor_in_source_snapshot(
            self.database.executor(),
            context.root_project.id,
            context.source_snapshot.id,
            text_anchor_id,
            expected_source_snapshot_chapter_id,
        )
        .await
        .map_err(galgame_context_record_error)
    }

    pub(super) async fn validate_line_adaptation_source(
        &self,
        project_id: i64,
        scene: &GalgameSceneRecord,
        presentation: &GalgameLinePresentationDocumentV3,
        text_anchor_id: Option<i64>,
    ) -> Result<(), AppError> {
        presentation
            .validate_source_identity(text_anchor_id)
            .map_err(AppError::InvalidArgument)?;
        if presentation.beat_ref.is_none() && presentation.after_beat_ref.is_none() {
            return Ok(());
        }
        let plan_id = scene
            .adaptation_plan_id
            .ok_or_else(|| AppError::InvalidArgument("场景缺少本地改编来源".into()))?;
        let unit_id = scene
            .adaptation_unit_id
            .as_deref()
            .ok_or_else(|| AppError::InvalidArgument("场景缺少本地单元".into()))?;
        let record = a4n_db::media_authoring::authoring_document(
            self.database.executor(),
            project_id,
            plan_id,
        )
        .await?;
        let source = record
            .inputs
            .sources
            .first()
            .filter(|source| source.source_snapshot_chapter_id == scene.source_snapshot_chapter_id)
            .ok_or_else(|| AppError::InvalidArgument("场景改编版本的原文不匹配".into()))?;
        let plan = serde_json::from_value(record.document)?;
        presentation
            .validate_adaptation(&plan, source.source_chapter_id, unit_id, text_anchor_id)
            .map_err(AppError::InvalidArgument)
    }
}
