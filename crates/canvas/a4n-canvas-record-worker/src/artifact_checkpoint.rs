use a4n_canvas_contract::CanvasNodeTarget;
use a4n_db::{
    DatabaseTransaction, TransactionTrait, generation::require_project_lifecycle_active_for_update,
    workflow,
};
use a4n_domain::{
    canvas::{WORKFLOW_KIND_VIDEO_CANVAS_GRAPH, canvas_node_step_key},
    project::ProjectSourceMode,
    workflow::WORKFLOW_STATUS_RUNNING,
};
use a4n_worker_db_adapter::{
    map_collaboration_db_error_preserving_internal, map_database_error, map_project_mutation_error,
    map_workflow_read_error_as_conflict,
};
use serde_json::Value;

use crate::{CanvasRecordWorker, ProjectAccessRole, WorkerFailure};

impl CanvasRecordWorker {
    pub(super) async fn begin_canvas_artifact_write(
        &self,
        user_id: i64,
        project_id: i64,
    ) -> Result<DatabaseTransaction, WorkerFailure> {
        let tx = self
            .state
            .database
            .connection()
            .begin()
            .await
            .map_err(map_database_error)?;
        require_canvas_artifact_write(&tx, user_id, project_id).await?;
        Ok(tx)
    }
}

pub(super) async fn require_canvas_artifact_write(
    tx: &DatabaseTransaction,
    user_id: i64,
    project_id: i64,
) -> Result<(), WorkerFailure> {
    a4n_db::collaboration::verify_project_permission(
        tx,
        project_id,
        user_id,
        ProjectAccessRole::Editor,
    )
    .await
    .map_err(map_collaboration_db_error_preserving_internal)?;
    require_project_lifecycle_active_for_update(tx, user_id, project_id)
        .await
        .map_err(|error| WorkerFailure::conflict(error.to_string()))?;
    let project = a4n_db::project::project_by_id_record(tx, project_id)
        .await
        .map_err(map_project_mutation_error)?
        .ok_or_else(|| WorkerFailure::not_found(format!("项目不存在: {project_id}")))?;
    if project
        .source_mode()
        .map_err(|error| WorkerFailure::invalid_request(error.to_string()))?
        != ProjectSourceMode::Freeform
    {
        return Err(WorkerFailure::invalid_request("画布产物只支持独立画布项目"));
    }
    Ok(())
}

pub(super) struct ActiveCanvasArtifactStep {
    pub step_key: String,
    pub current_step_key: String,
    pub input: Value,
}

pub(super) async fn active_canvas_artifact_step(
    tx: &DatabaseTransaction,
    target: CanvasNodeTarget,
    workflow_run_id: i64,
    graph_version: i32,
) -> Result<ActiveCanvasArtifactStep, WorkerFailure> {
    let step_key = canvas_node_step_key(target.node_id).map_err(WorkerFailure::invalid_request)?;
    let run = workflow::locked_workflow_run_by_id(tx, workflow_run_id)
        .await
        .map_err(map_workflow_read_error_as_conflict)?;
    if run.project_id != Some(target.project_id)
        || run.workflow_kind != WORKFLOW_KIND_VIDEO_CANVAS_GRAPH
        || run.scope_table.as_deref() != Some("canvas_graph")
        || run.scope_id != Some(target.graph_id)
        || run.status != WORKFLOW_STATUS_RUNNING
    {
        return Err(WorkerFailure::conflict(
            "画布产物必须由该画布的运行中工作流保存",
        ));
    }
    let current_step_key = run
        .current_step_key
        .ok_or_else(|| WorkerFailure::conflict("画布工作流缺少当前步骤"))?;
    let input = workflow::workflow_checkpoint_summary_by_step_in(tx, run.id, &step_key)
        .await
        .map_err(map_workflow_read_error_as_conflict)?
        .filter(|step| step.status == WORKFLOW_STATUS_RUNNING)
        .and_then(|step| step.input_fingerprint_json)
        .ok_or_else(|| WorkerFailure::conflict("画布节点产物缺少运行检查点"))?;
    if input["project_id"].as_i64() != Some(target.project_id)
        || input["graph_id"].as_i64() != Some(target.graph_id)
        || input["node_id"].as_i64() != Some(target.node_id)
        || graph_version <= 0
        || input["graph_version"].as_i64() != Some(i64::from(graph_version))
    {
        return Err(WorkerFailure::conflict("画布产物与运行检查点范围不一致"));
    }
    Ok(ActiveCanvasArtifactStep {
        step_key,
        current_step_key,
        input,
    })
}
