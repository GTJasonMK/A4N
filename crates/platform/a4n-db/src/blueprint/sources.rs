use a4n_domain::project::{BlueprintRecord, ProjectRecord};
use sea_orm::ConnectionTrait;

use super::BlueprintDbError;
use crate::{
    generation::PROJECT_GATE_ACTIVE,
    outline::{OutlineGenerationSourceRows, load_outline_generation_source_rows_for_update},
    project::{
        PROJECT_KIND_TEXT, novel_blueprint_for_project, project_by_id_for_update,
        project_record_from_model,
    },
};

pub(crate) struct BlueprintMutationRows {
    pub project: ProjectRecord,
    pub blueprint: Option<BlueprintRecord>,
}

pub(crate) async fn locked_blueprint_materials<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    operation: &str,
) -> Result<BlueprintMutationRows, BlueprintDbError> {
    let project = project_by_id_for_update(db, project_id)
        .await?
        .map(project_record_from_model)
        .ok_or_else(|| BlueprintDbError::NotFound(format!("项目不存在: {project_id}")))?;
    validate_blueprint_project(&project, operation)?;
    // Exclude concurrent inserts without loading or blocking unrelated novel materials.
    db.execute_unprepared(
        "LOCK TABLE novel_blueprint, blueprint_version, blueprint_character, blueprint_relationship
         IN SHARE ROW EXCLUSIVE MODE",
    )
    .await?;
    Ok(BlueprintMutationRows {
        blueprint: novel_blueprint_for_project(db, project_id).await?,
        project,
    })
}

pub(crate) async fn locked_blueprint_sources<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    operation: &str,
) -> Result<OutlineGenerationSourceRows, BlueprintDbError> {
    let rows = load_outline_generation_source_rows_for_update(db, project_id)
        .await?
        .ok_or_else(|| BlueprintDbError::NotFound(format!("项目不存在: {project_id}")))?;
    validate_blueprint_project(&rows.project, operation)?;
    Ok(rows)
}

pub(crate) fn validate_blueprint_project(
    project: &ProjectRecord,
    operation: &str,
) -> Result<(), BlueprintDbError> {
    if project.lifecycle_gate != PROJECT_GATE_ACTIVE {
        return Err(BlueprintDbError::InvalidArgument(format!(
            "项目当前状态不允许{operation}: {}",
            project.lifecycle_gate
        )));
    }
    if project.project_kind != PROJECT_KIND_TEXT {
        return Err(BlueprintDbError::InvalidArgument(
            "只有文本创作项目可以保存故事蓝图".to_string(),
        ));
    }
    Ok(())
}
