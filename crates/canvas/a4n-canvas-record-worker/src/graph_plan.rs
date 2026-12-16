use std::collections::{BTreeSet, HashMap, HashSet};

use a4n_canvas_contract::{
    CanvasNodeTarget, CanvasPlannedNode, source_text::canvas_document_with_text_snapshot,
};
use a4n_canvas_record_worker_contract::{
    CanvasGraphNodeExecutionKind, CanvasGraphPlan, CanvasGraphPlanInput, CanvasWorkflowPlan,
};
use a4n_db::canvas::{
    CanvasGraphRecordDocument, canvas_record_topological_node_ids,
    validate_canvas_record_document_edge_contract,
};
use a4n_db::workflow::WorkflowCheckpointSummary;
use a4n_domain::{
    canvas::{
        CANVAS_TEXT_ASSET_SNAPSHOT_KEY, CanvasTextAssetRecord, WORKFLOW_KIND_VIDEO_CANVAS_GRAPH,
        canvas_node_step_key, canvas_source_snapshot_node_ids, is_canvas_text_asset_version_valid,
        referenced_canvas_text_asset_ids, validate_canvas_text_asset_snapshot,
    },
    workflow::{WORKFLOW_STATUS_COMPLETED, require_positive_workflow_run_id},
};
use a4n_worker_db_adapter::map_workflow_read_error_as_conflict;
use serde_json::{Value, json};

use super::{CanvasRecordWorker, ProjectAccessRole, Utc, WorkerFailure, canvas_db_error};

#[cfg(test)]
mod tests;

impl CanvasRecordWorker {
    pub async fn plan(
        &self,
        user_id: i64,
        input: CanvasGraphPlanInput,
    ) -> Result<CanvasGraphPlan, WorkerFailure> {
        let project_id = input.project_id();
        self.state
            .verify_project_permission(project_id, user_id, ProjectAccessRole::Editor)
            .await?;
        match input {
            CanvasGraphPlanInput::Graph(input) => {
                let document = self.execution_document(project_id, input.graph_id).await?;
                begin_plan(&document, input.target_node_id, None)
            }
            CanvasGraphPlanInput::SingleNode(input) => {
                let document = self.execution_document(project_id, input.graph_id).await?;
                begin_plan(&document, None, Some(input.node_id))
            }
            CanvasGraphPlanInput::Resume {
                workflow_run_id, ..
            } => self.resume_plan(project_id, workflow_run_id).await,
        }
    }

    pub(super) async fn execution_document(
        &self,
        project_id: i64,
        graph_id: i64,
    ) -> Result<CanvasGraphRecordDocument, WorkerFailure> {
        let document = a4n_db::canvas::get_or_create_canvas_graph_record(
            self.state.database.connection(),
            project_id,
            Some(graph_id),
            Utc::now().naive_utc(),
        )
        .await
        .map_err(canvas_db_error)?;
        validate_canvas_record_document_edge_contract(&document).map_err(canvas_db_error)?;
        Ok(document)
    }

    pub(super) async fn node_execution_document(
        &self,
        target: CanvasNodeTarget,
        expected_graph_version: Option<i32>,
        workflow_run_id: Option<i64>,
    ) -> Result<
        (
            CanvasGraphRecordDocument,
            Option<Vec<WorkflowCheckpointSummary>>,
        ),
        WorkerFailure,
    > {
        let document = self
            .execution_document(target.project_id, target.graph_id)
            .await?;
        if let Some(expected_version) = expected_graph_version
            && expected_version != document.graph.version
        {
            return Err(canvas_db_error(
                a4n_db::canvas::CanvasDbError::VersionConflict {
                    graph_id: target.graph_id,
                    expected_version,
                    current_version: document.graph.version,
                },
            ));
        }
        let run = match workflow_run_id {
            Some(id) => Some(
                a4n_db::workflow::workflow_run_summary_by_id(self.state.database.executor(), id)
                    .await
                    .map_err(map_workflow_read_error_as_conflict)?,
            ),
            None => None,
        };
        let document = canvas_document_with_text_snapshot(document, run.as_ref(), target.node_id)
            .map_err(WorkerFailure::invalid_request)?;
        let checkpoints = match run {
            Some(run) => Some(
                a4n_db::workflow::workflow_checkpoint_summaries(&self.state.database, run.id)
                    .await
                    .map_err(map_workflow_read_error_as_conflict)?,
            ),
            None => None,
        };
        Ok((document, checkpoints))
    }

    async fn resume_plan(
        &self,
        project_id: i64,
        workflow_run_id: i64,
    ) -> Result<CanvasGraphPlan, WorkerFailure> {
        require_positive_workflow_run_id(workflow_run_id)
            .map_err(WorkerFailure::invalid_request)?;
        let db = self.state.database.executor();
        let run = a4n_db::workflow::workflow_run_summary_by_id(db, workflow_run_id)
            .await
            .map_err(map_workflow_read_error_as_conflict)?;
        if run.project_id != Some(project_id)
            || run.workflow_kind != WORKFLOW_KIND_VIDEO_CANVAS_GRAPH
        {
            return Err(WorkerFailure::invalid_request("工作流不属于该画布项目"));
        }
        let graph_id = run
            .scope_id
            .filter(|_| run.scope_table.as_deref() == Some("canvas_graph"))
            .ok_or_else(|| WorkerFailure::conflict("画布运行缺少 canvas_graph scope"))?;
        let mode = run
            .mode
            .ok_or_else(|| WorkerFailure::conflict("画布运行缺少 mode"))?;
        let fingerprint = run.input_fingerprint_json.as_ref();
        let target_node_id = fingerprint
            .and_then(|input| input.get("target_node_id"))
            .and_then(Value::as_i64);
        let single_node_id = if mode == "single_node" {
            Some(
                fingerprint
                    .and_then(|input| input.get("node_id"))
                    .and_then(Value::as_i64)
                    .ok_or_else(|| WorkerFailure::conflict("单节点运行缺少 node_id"))?,
            )
        } else {
            None
        };

        let document = self.execution_document(project_id, graph_id).await?;
        let previous_version = fingerprint
            .and_then(|input| input.get("graph_version"))
            .and_then(Value::as_i64)
            .ok_or_else(|| WorkerFailure::conflict("画布工作流输入缺少 graph_version"))?;
        if previous_version != i64::from(document.graph.version) {
            return Err(WorkerFailure::conflict(format!(
                "画布已在 workflow 运行后变更: workflow_graph_version={previous_version}, current={}",
                document.graph.version
            )));
        }
        let source_nodes =
            canvas_source_snapshot_node_ids(&document, single_node_id.or(target_node_id))
                .map_err(WorkerFailure::invalid_request)?;
        validate_canvas_text_asset_snapshot(
            fingerprint.and_then(|input| input.get(CANVAS_TEXT_ASSET_SNAPSHOT_KEY)),
            &document,
            &source_nodes,
        )
        .map_err(WorkerFailure::conflict)?;
        let runnable = runnable_nodes(&document, target_node_id, single_node_id, &source_nodes)?;
        let completed = a4n_db::workflow::workflow_checkpoint_step_statuses(db, workflow_run_id)
            .await
            .map_err(map_workflow_read_error_as_conflict)?
            .into_iter()
            .filter_map(|(key, status)| (status == WORKFLOW_STATUS_COMPLETED).then_some(key))
            .collect::<HashSet<_>>();
        let mut pending = Vec::new();
        for node in runnable {
            let key = canvas_node_step_key(node.id).map_err(WorkerFailure::invalid_request)?;
            if !completed.contains(&key) {
                pending.push(node);
            }
        }
        graph_plan(
            &document,
            mode,
            pending,
            CanvasWorkflowPlan::Resume { workflow_run_id },
        )
    }
}

fn begin_plan(
    document: &CanvasGraphRecordDocument,
    target_node_id: Option<i64>,
    single_node_id: Option<i64>,
) -> Result<CanvasGraphPlan, WorkerFailure> {
    let source_nodes = canvas_source_snapshot_node_ids(document, single_node_id.or(target_node_id))
        .map_err(WorkerFailure::invalid_request)?;
    let runnable = runnable_nodes(document, target_node_id, single_node_id, &source_nodes)?;
    if runnable.is_empty() {
        return Err(WorkerFailure::invalid_request("画布中没有可执行的操作节点"));
    }
    let asset_ids = referenced_canvas_text_asset_ids(document, &source_nodes)
        .map_err(WorkerFailure::invalid_request)?;
    let assets: Vec<CanvasTextAssetRecord> = asset_ids
        .into_iter()
        .map(|id| {
            let mut asset = document
                .text_assets
                .iter()
                .find(|asset| asset.id == id)
                .cloned()
                .ok_or_else(|| {
                    WorkerFailure::not_found(format!("画布工作流引用的文本素材不存在: {id}"))
                })?;
            if !is_canvas_text_asset_version_valid(&asset) {
                return Err(WorkerFailure::conflict(format!(
                    "画布工作流引用的文本素材版本无效: {id}/{}",
                    asset.current_version
                )));
            }
            asset.versions.clear();
            Ok(asset)
        })
        .collect::<Result<_, _>>()?;

    let graph_id = document.graph.id;
    let suffix = Utc::now().timestamp_micros();
    let mut fingerprint = json!({
        "project_id": document.graph.project_id,
        "graph_id": graph_id,
        "graph_kind": document.graph.graph_kind,
        "graph_version": document.graph.version,
        "runnable_node_ids": runnable.iter().map(|node| node.id).collect::<Vec<_>>(),
        (CANVAS_TEXT_ASSET_SNAPSHOT_KEY): assets,
    });
    let (mode, business_key) = if let Some(node_id) = single_node_id {
        fingerprint["node_id"] = json!(node_id);
        fingerprint["mode"] = json!("single_node");
        (
            "single_node",
            format!("{WORKFLOW_KIND_VIDEO_CANVAS_GRAPH}:{graph_id}:single_node:{node_id}:{suffix}"),
        )
    } else {
        fingerprint["target_node_id"] = json!(target_node_id);
        let mode = if target_node_id.is_some() {
            "run_to_node"
        } else {
            "full_graph"
        };
        (
            mode,
            format!("{WORKFLOW_KIND_VIDEO_CANVAS_GRAPH}:{graph_id}:{mode}:graph:{suffix}"),
        )
    };
    graph_plan(
        document,
        mode.to_string(),
        runnable,
        CanvasWorkflowPlan::Begin {
            business_key,
            input_fingerprint_json: fingerprint,
        },
    )
}

fn graph_plan(
    document: &CanvasGraphRecordDocument,
    mode: String,
    runnable_nodes: Vec<CanvasPlannedNode>,
    workflow: CanvasWorkflowPlan,
) -> Result<CanvasGraphPlan, WorkerFailure> {
    let next_step_key = runnable_nodes
        .first()
        .map(|node| canvas_node_step_key(node.id))
        .transpose()
        .map_err(WorkerFailure::invalid_request)?;
    Ok(CanvasGraphPlan {
        project_id: document.graph.project_id,
        graph_id: document.graph.id,
        graph_version: document.graph.version,
        mode,
        runnable_nodes,
        next_step_key,
        workflow,
    })
}

fn runnable_nodes(
    document: &CanvasGraphRecordDocument,
    target_node_id: Option<i64>,
    single_node_id: Option<i64>,
    source_nodes: &BTreeSet<i64>,
) -> Result<Vec<CanvasPlannedNode>, WorkerFailure> {
    use CanvasGraphNodeExecutionKind::{AudioOutput, ImageOutput, TextOutput, VideoOutput};

    if let Some(node_id) = single_node_id.or(target_node_id) {
        let node = document
            .nodes
            .iter()
            .find(|node| node.id == node_id)
            .ok_or_else(|| WorkerFailure::not_found(format!("画布节点不存在: {node_id}")))?;
        let kind = CanvasGraphNodeExecutionKind::from_node_kind(&node.node_kind);
        if single_node_id.is_some() {
            let kind = kind.map_err(WorkerFailure::invalid_request)?;
            return Ok(vec![CanvasPlannedNode { id: node_id, kind }]);
        }
        if !matches!(
            kind,
            Ok(TextOutput | ImageOutput | VideoOutput | AudioOutput)
        ) {
            return Err(WorkerFailure::invalid_request(
                "运行到此节点只能锚定输出节点",
            ));
        }
    }
    let executable = document
        .nodes
        .iter()
        .filter_map(|node| {
            CanvasGraphNodeExecutionKind::from_node_kind(&node.node_kind)
                .ok()
                .map(|kind| (node.id, kind))
        })
        .collect::<HashMap<_, _>>();
    Ok(canvas_record_topological_node_ids(document)
        .map_err(canvas_db_error)?
        .into_iter()
        .filter(|id| source_nodes.contains(id))
        .filter_map(|id| {
            executable
                .get(&id)
                .map(|&kind| CanvasPlannedNode { id, kind })
        })
        .collect())
}
