use a4n_db::{ConnectionTrait, project::ProjectFamilyContext};
use a4n_error::AppError;
use a4n_galgame_core::pipeline::persist::GalgameScriptPersistPlan;
use a4n_galgame_core::rules::{
    parse_and_validate_presentation_projection, validate_line_semantics, validate_positive_id,
    validate_scene_entry_kind,
};

mod rules;
mod scope;

use scope::GalgamePersistValidationScope;

pub(super) async fn validate_plan(
    db: &impl ConnectionTrait,
    context: &ProjectFamilyContext,
    plan: &GalgameScriptPersistPlan,
) -> Result<(), AppError> {
    if plan.scenes.is_empty() {
        return Err(AppError::InvalidArgument(
            "Galgame persist_script 至少需要一个场".into(),
        ));
    }
    let scope = GalgamePersistValidationScope::load(db, plan).await?;
    for scene in &plan.scenes {
        validate_positive_id(i64::from(scene.scene_index), "scene_index")?;
        validate_positive_id(
            scene.source_snapshot_chapter_id,
            "source_snapshot_chapter_id",
        )?;
        scope.validate_source_snapshot_chapter(context, scene.source_snapshot_chapter_id)?;
        validate_scene_entry_kind(&scene.entry_kind)?;
        if scene.next_scene_index == Some(scene.scene_index) {
            return Err(AppError::InvalidArgument(format!(
                "Galgame 场 next_scene_index 不能指向自身: scene_index={}",
                scene.scene_index
            )));
        }
        scope.validate_scene_participants_json(context, &scene.participants_json)?;
        for line in &scene.lines {
            validate_positive_id(i64::from(line.line_index), "line_index")?;
            validate_line_semantics(
                &line.line_type,
                line.speaker_profile_id,
                line.expression.as_deref(),
                line.pose.as_deref(),
            )?;
            parse_and_validate_presentation_projection(
                &line.presentation_json,
                line.speaker_profile_id,
                line.expression.as_deref(),
                line.pose.as_deref(),
                line.position.as_deref(),
                &format!("Galgame persist 第 {} 行", line.line_index),
            )?;
            if let Some(speaker_profile_id) = line.speaker_profile_id {
                scope.validate_speaker_profile(context, speaker_profile_id)?;
            }
            if let Some(text_anchor_id) = line.text_anchor_id {
                scope.validate_text_anchor(
                    context,
                    text_anchor_id,
                    Some(scene.source_snapshot_chapter_id),
                )?;
            }
        }
    }
    Ok(())
}
