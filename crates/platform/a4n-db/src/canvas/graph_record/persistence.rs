#[cfg(any(feature = "canvas-storage", test))]
pub(super) const GRAPH_KIND_VIDEO_STUDIO: &str = "video_studio";

mod context;
#[cfg(any(feature = "canvas-storage", test))]
mod document;
#[cfg(any(feature = "canvas-storage", test))]
mod graph_write;
#[cfg(any(feature = "canvas-storage", test))]
mod media_inputs;
#[cfg(any(feature = "canvas-storage", test))]
mod save;
mod text_assets;
#[cfg(any(feature = "canvas-storage", test))]
mod topology;

use a4n_db_models::models::canvas::canvas_graph;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QuerySelect};

use crate::canvas::CanvasDbError;

#[cfg(any(feature = "canvas-storage", test))]
pub use document::get_or_create_canvas_graph_record;
#[cfg(any(feature = "canvas-storage", test))]
pub use save::save_canvas_graph_record;
pub use text_assets::{
    canvas_text_asset_versions_by_project_record, canvas_text_asset_versions_record,
    canvas_text_assets_by_project_record, upsert_canvas_text_asset_record,
};

pub async fn canvas_graph_version(
    db: &impl ConnectionTrait,
    project_id: i64,
    graph_id: i64,
) -> Result<i32, CanvasDbError> {
    canvas_graph::Entity::find_by_id(graph_id)
        .filter(canvas_graph::Column::ProjectId.eq(project_id))
        .select_only()
        .column(canvas_graph::Column::Version)
        .into_tuple::<i32>()
        .one(db)
        .await?
        .ok_or_else(|| {
            CanvasDbError::NotFound(format!("项目 {project_id} 中的画布不存在: {graph_id}"))
        })
}
