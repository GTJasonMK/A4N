use a4n_db_models::models::{
    canvas::{canvas_edge, canvas_graph, canvas_node, canvas_text_asset},
    source_sync::{source_sync_conflict, source_sync_decision, source_sync_run},
    video_project::{assembly_clip, assembly_timeline, video_segment},
};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QuerySelect, QueryTrait};

use crate::galgame::{
    delete_galgame_script_records_for_project, delete_galgame_story_graph_revisions,
    delete_galgame_story_runtime_states_for_project,
};
use crate::project as project_db;
use crate::project::delete::ProjectDeleteDbError;

pub(super) async fn delete_project_media_and_source_data<C>(
    db: &C,
    project_id: i64,
) -> Result<(), ProjectDeleteDbError>
where
    C: ConnectionTrait,
{
    delete_source_sync_records(db, project_id).await?;
    delete_video_project_records(db, project_id).await?;
    delete_galgame_story_runtime_states_for_project(db, project_id).await?;
    delete_galgame_story_graph_revisions(db, project_id).await?;
    delete_galgame_script_records_for_project(db, project_id).await?;
    project_db::delete_project_generation_media_graph(db, project_id).await?;
    delete_canvas_project_records(db, project_id).await?;
    Ok(())
}

async fn delete_canvas_project_records(
    db: &impl ConnectionTrait,
    project_id: i64,
) -> Result<(), ProjectDeleteDbError> {
    let graph_ids = canvas_graph::Entity::find()
        .select_only()
        .column(canvas_graph::Column::Id)
        .filter(canvas_graph::Column::ProjectId.eq(project_id))
        .into_query();
    canvas_edge::Entity::delete_many()
        .filter(canvas_edge::Column::GraphId.in_subquery(graph_ids.clone()))
        .exec(db)
        .await?;
    canvas_node::Entity::delete_many()
        .filter(canvas_node::Column::GraphId.in_subquery(graph_ids))
        .exec(db)
        .await?;
    canvas_graph::Entity::delete_many()
        .filter(canvas_graph::Column::ProjectId.eq(project_id))
        .exec(db)
        .await?;
    canvas_text_asset::Entity::delete_many()
        .filter(canvas_text_asset::Column::ProjectId.eq(project_id))
        .exec(db)
        .await?;
    Ok(())
}

async fn delete_source_sync_records(
    db: &impl ConnectionTrait,
    project_id: i64,
) -> Result<(), ProjectDeleteDbError> {
    let conflict_ids = source_sync_conflict::Entity::find()
        .select_only()
        .column(source_sync_conflict::Column::Id)
        .filter(source_sync_conflict::Column::DerivedProjectId.eq(project_id))
        .into_query();
    source_sync_decision::Entity::delete_many()
        .filter(source_sync_decision::Column::ConflictId.in_subquery(conflict_ids))
        .exec(db)
        .await?;
    source_sync_conflict::Entity::delete_many()
        .filter(source_sync_conflict::Column::DerivedProjectId.eq(project_id))
        .exec(db)
        .await?;
    source_sync_run::Entity::delete_many()
        .filter(source_sync_run::Column::DerivedProjectId.eq(project_id))
        .exec(db)
        .await?;
    Ok(())
}

async fn delete_video_project_records(
    db: &impl ConnectionTrait,
    project_id: i64,
) -> Result<(), ProjectDeleteDbError> {
    let timeline_ids = assembly_timeline::Entity::find()
        .select_only()
        .column(assembly_timeline::Column::Id)
        .filter(assembly_timeline::Column::ProjectId.eq(project_id))
        .into_query();
    assembly_clip::Entity::delete_many()
        .filter(assembly_clip::Column::TimelineId.in_subquery(timeline_ids))
        .exec(db)
        .await?;
    assembly_timeline::Entity::delete_many()
        .filter(assembly_timeline::Column::ProjectId.eq(project_id))
        .exec(db)
        .await?;
    video_segment::Entity::delete_many()
        .filter(video_segment::Column::ProjectId.eq(project_id))
        .exec(db)
        .await?;
    Ok(())
}
