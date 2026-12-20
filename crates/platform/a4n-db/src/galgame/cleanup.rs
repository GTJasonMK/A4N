#[cfg(any(feature = "galgame-storage", test))]
mod lines;
mod project;
mod queries;
#[cfg(any(feature = "galgame-storage", test))]
mod scenes;
mod script;

use a4n_db_models::models::{
    galgame::{galgame_story_graph, galgame_story_runtime_state},
    media::media_binding,
};
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QuerySelect,
};
use std::collections::HashSet;

use self::queries::{
    media_asset_ids_for_generation_specs_record, prompt_artifact_ids_for_generation_specs_record,
};
use crate::{
    generation::delete_generation_spec_records_by_ids, media::delete_unbound_project_media_assets,
};

#[cfg(any(feature = "galgame-storage", test))]
pub(super) use lines::{
    delete_galgame_line_generation_media_graph_record,
    delete_galgame_line_visual_generation_media_graph_record,
};
pub(crate) use project::delete_galgame_target_generation_media_graph_record;
pub(crate) use queries::galgame_portrait_spec_references_lines;
#[cfg(any(feature = "galgame-storage", test))]
pub(super) use scenes::delete_galgame_scene_visual_generation_media_graph_record;
pub(crate) use script::{GalgameScriptCleanupResult, delete_galgame_script_records_for_project};

pub(crate) async fn delete_galgame_story_runtime_states_for_project(
    db: &impl ConnectionTrait,
    project_id: i64,
) -> Result<(), DbErr> {
    galgame_story_runtime_state::Entity::delete_many()
        .filter(galgame_story_runtime_state::Column::ProjectId.eq(project_id))
        .exec(db)
        .await?;
    Ok(())
}

pub(crate) async fn delete_galgame_story_graph_revisions(
    db: &impl ConnectionTrait,
    project_id: i64,
) -> Result<(), DbErr> {
    galgame_story_graph::Entity::delete_many()
        .filter(galgame_story_graph::Column::ProjectId.eq(project_id))
        .exec(db)
        .await?;
    Ok(())
}

async fn delete_generation_media_graph<C>(
    db: &C,
    project_id: i64,
    generation_spec_ids: Vec<i64>,
    binding_condition: Condition,
) -> Result<(), DbErr>
where
    C: ConnectionTrait,
{
    let prompt_artifact_ids =
        prompt_artifact_ids_for_generation_specs_record(db, &generation_spec_ids).await?;
    let bound_media_asset_ids = media_binding::Entity::find()
        .select_only()
        .column(media_binding::Column::MediaAssetId)
        .filter(binding_condition.clone())
        .into_tuple::<i64>()
        .all(db)
        .await?;
    media_binding::Entity::delete_many()
        .filter(binding_condition)
        .exec(db)
        .await?;
    let provenance_media_asset_ids =
        media_asset_ids_for_generation_specs_record(db, &generation_spec_ids).await?;
    delete_unbound_project_media_assets(
        db,
        project_id,
        bound_media_asset_ids
            .into_iter()
            .chain(provenance_media_asset_ids)
            .collect::<HashSet<_>>(),
    )
    .await?;
    delete_generation_spec_records_by_ids(db, generation_spec_ids, prompt_artifact_ids).await
}

#[cfg(test)]
mod tests;
