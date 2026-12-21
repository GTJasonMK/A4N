use a4n_db_models::models::project::novel_project;
use a4n_domain::project::ProjectSourceMode;
use sea_orm::{ConnectionTrait, EntityTrait, FromQueryResult, QuerySelect};

#[cfg(any(feature = "canvas-storage", test))]
use super::GRAPH_KIND_VIDEO_STUDIO;
use crate::canvas::{CanvasDbError, PROJECT_KIND_CANVAS, PROJECT_KIND_COMIC};

#[cfg(any(feature = "canvas-storage", test))]
const GRAPH_KIND_TEMPLATE: &str = "template";

#[derive(FromQueryResult)]
struct CanvasProjectIdentity {
    project_kind: String,
    root_project_id: Option<i64>,
    source_snapshot_id: Option<i64>,
}

#[cfg(any(feature = "canvas-storage", test))]
pub(super) async fn require_canvas_project_record<C>(
    db: &C,
    project_id: i64,
) -> Result<(), CanvasDbError>
where
    C: ConnectionTrait,
{
    let mode = require_project_source_mode(
        db,
        project_id,
        &[PROJECT_KIND_CANVAS],
        "画布工作台当前只支持独立画布项目",
    )
    .await?;
    if mode != ProjectSourceMode::Freeform {
        return Err(CanvasDbError::InvalidArgument(
            "画布项目来源身份无效".to_string(),
        ));
    }
    Ok(())
}

pub(super) async fn require_canvas_text_asset_project_record<C>(
    db: &C,
    project_id: i64,
) -> Result<(), CanvasDbError>
where
    C: ConnectionTrait,
{
    require_project_source_mode(
        db,
        project_id,
        &[PROJECT_KIND_CANVAS, PROJECT_KIND_COMIC],
        "项目文本素材仅支持画布和漫画项目",
    )
    .await
    .map(drop)
}

async fn require_project_source_mode(
    db: &impl ConnectionTrait,
    project_id: i64,
    allowed_kinds: &[&str],
    unsupported_message: &str,
) -> Result<ProjectSourceMode, CanvasDbError> {
    let project = novel_project::Entity::find_by_id(project_id)
        .select_only()
        .column(novel_project::Column::ProjectKind)
        .column(novel_project::Column::RootProjectId)
        .column(novel_project::Column::SourceSnapshotId)
        .into_model::<CanvasProjectIdentity>()
        .one(db)
        .await?
        .ok_or_else(|| CanvasDbError::NotFound(format!("项目不存在: {project_id}")))?;
    if !allowed_kinds.contains(&project.project_kind.as_str()) {
        return Err(CanvasDbError::InvalidArgument(
            unsupported_message.to_string(),
        ));
    }
    ProjectSourceMode::from_identity(
        &project.project_kind,
        project.root_project_id,
        project.source_snapshot_id,
    )
    .map_err(|error| CanvasDbError::InvalidArgument(format!("项目 {project_id}: {error}")))
}

#[cfg(any(feature = "canvas-storage", test))]
pub(super) fn normalize_canvas_record_graph_kind(
    value: &str,
) -> Result<&'static str, CanvasDbError> {
    match value.trim() {
        GRAPH_KIND_VIDEO_STUDIO => Ok(GRAPH_KIND_VIDEO_STUDIO),
        GRAPH_KIND_TEMPLATE => Ok(GRAPH_KIND_TEMPLATE),
        other => Err(CanvasDbError::InvalidArgument(format!(
            "未知画布类型: {other}"
        ))),
    }
}
