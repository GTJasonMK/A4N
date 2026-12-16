use std::collections::{HashMap, HashSet};

use super::deletion::delete_galgame_script_records_for_project;
use super::persistence::persist_galgame_script_record;
use crate::galgame::{
    GalgameScriptRecordError, PersistGalgameScriptRecordInput,
    delete_galgame_target_generation_media_graph_record,
};
use crate::media_authoring::{AuthoringDocumentError, visit_adopted_authoring_dependencies};
use a4n_db_models::models::galgame::galgame_script;
use a4n_domain::{
    galgame::SCENE_ENTRY_BRANCH,
    media_authoring::{
        AdaptationPlanV1, AdaptationTarget, AuthoringDocumentKind, AuthoringDocumentStatus,
    },
};

/// The caller holds the project write lock for the publication transaction.
pub async fn replace_galgame_script_in_transaction(
    tx: &impl crate::DbTransactionExecutor,
    input: PersistGalgameScriptRecordInput,
) -> Result<galgame_script::Model, GalgameScriptRecordError> {
    let project_id = input.project_id;
    let expected_story_graph_revision = input.expected_story_graph_revision;
    let story_graph = input.story_graph.clone();
    let reference = input.branch_plan.as_ref().ok_or_else(|| {
        GalgameScriptRecordError::InvalidArgument("生成游戏脚本必须记录实际采用的分支计划".into())
    })?;
    let branch = crate::media_authoring::authoring_document(tx, project_id, reference.id)
        .await
        .map_err(authoring_error)?;
    if branch.reference() != *reference
        || branch.status != AuthoringDocumentStatus::Adopted
        || branch.kind != AuthoringDocumentKind::GalgameBranchPlan
        || branch.source_snapshot_id != input.source_snapshot_id
    {
        return Err(GalgameScriptRecordError::InvalidArgument(
            "剧本依赖的分支或改编计划已变化".into(),
        ));
    }
    let mut scene_sources = HashMap::<_, Vec<_>>::new();
    for scene in &input.scenes {
        match (
            scene.adaptation_plan_id,
            scene.adaptation_plan_revision,
            scene.adaptation_unit_id.as_deref(),
        ) {
            (Some(id), Some(revision), Some(unit_id)) => scene_sources
                .entry(id)
                .or_default()
                .push((scene.source_snapshot_chapter_id, revision, unit_id)),
            (None, None, None) if scene.entry_kind == SCENE_ENTRY_BRANCH => {}
            _ => {
                return Err(GalgameScriptRecordError::InvalidArgument(format!(
                    "Galgame 场 {} 缺少本地改编单元",
                    scene.scene_index
                )));
            }
        }
    }
    visit_adopted_authoring_dependencies(tx, project_id, &branch.inputs.dependencies, |record| {
        let Some(scenes) = scene_sources.remove(&record.id) else {
            return Ok(());
        };
        let plan: AdaptationPlanV1 = serde_json::from_value(record.document)
            .map_err(|error| AuthoringDocumentError::InvalidArgument(error.to_string()))?;
        let units = plan
            .units
            .iter()
            .map(|unit| unit.id.as_str())
            .collect::<HashSet<_>>();
        if plan.target != AdaptationTarget::Galgame
            || scenes.iter().any(|(chapter_id, revision, unit_id)| {
                record.source_snapshot_id != input.source_snapshot_id
                    || record.revision != *revision
                    || !record.inputs.sources.iter().any(|source| {
                        source.root_project_id == input.root_project_id
                            && source.source_snapshot_chapter_id == *chapter_id
                    })
                    || !units.contains(unit_id)
            })
        {
            return Err(AuthoringDocumentError::InvalidArgument(
                "Galgame 场的本地改编单元或来源版本已变化".into(),
            ));
        }
        Ok(())
    })
    .await
    .map_err(authoring_error)?;
    if !scene_sources.is_empty() {
        return Err(GalgameScriptRecordError::InvalidArgument(
            "剧本引用未被分支计划采用的改编计划".into(),
        ));
    }
    delete_galgame_target_generation_media_graph_record(tx, project_id).await?;
    delete_galgame_script_records_for_project(tx, project_id).await?;
    let script = persist_galgame_script_record(tx, input).await?;
    crate::galgame::save_galgame_story_graph_revision_in_transaction(
        tx,
        project_id,
        expected_story_graph_revision,
        "generated",
        story_graph,
    )
    .await?;
    Ok(script)
}

fn authoring_error(
    error: crate::media_authoring::AuthoringDocumentError,
) -> GalgameScriptRecordError {
    match error {
        crate::media_authoring::AuthoringDocumentError::Database(error) => {
            GalgameScriptRecordError::Database(error)
        }
        error => GalgameScriptRecordError::InvalidArgument(error.to_string()),
    }
}
