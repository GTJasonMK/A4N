use crate::{
    input_rules::{canvas_config_string, incoming_edges, source_node},
    source_checkpoint::source_operation_checkpoint_output,
};
use a4n_domain::canvas::{
    CANVAS_TEXT_ASSET_SNAPSHOT_KEY, CanvasGraphRecordDocument, CanvasNodeRecord,
    WORKFLOW_KIND_VIDEO_CANVAS_GRAPH, canvas_source_snapshot_node_ids, source_canvas_text_asset_id,
    validate_canvas_text_asset_snapshot,
};
use a4n_domain::workflow::{WorkflowCheckpointSummary, WorkflowRunSummary};
use serde_json::Value;

pub struct CanvasTextSourceContext {
    pub text: String,
    pub canvas_text_asset_id: Option<i64>,
    pub source_node_ids: Vec<i64>,
}

pub fn canvas_document_with_text_snapshot(
    mut document: CanvasGraphRecordDocument,
    run: Option<&WorkflowRunSummary>,
    node_id: i64,
) -> Result<CanvasGraphRecordDocument, String> {
    let source_nodes = canvas_source_snapshot_node_ids(&document, Some(node_id))?;
    if let Some(run) = run {
        if run.workflow_kind != WORKFLOW_KIND_VIDEO_CANVAS_GRAPH
            || run.project_id != Some(document.graph.project_id)
            || run.scope_table.as_deref() != Some("canvas_graph")
            || run.scope_id != Some(document.graph.id)
        {
            return Err(format!("工作流运行 {} 与当前画布不匹配", run.id));
        }
        let snapshot = run
            .input_fingerprint_json
            .as_ref()
            .and_then(|input| input.get(CANVAS_TEXT_ASSET_SNAPSHOT_KEY));
        document.text_assets =
            validate_canvas_text_asset_snapshot(snapshot, &document, &source_nodes)?;
    }
    Ok(document)
}

pub fn collect_canvas_text_source_context(
    node: &CanvasNodeRecord,
    document: &CanvasGraphRecordDocument,
    checkpoints: Option<&[WorkflowCheckpointSummary]>,
    consumer_label: &str,
) -> Result<CanvasTextSourceContext, String> {
    let mut source_parts = Vec::new();
    let mut source_node_ids = Vec::new();
    let mut canvas_text_asset_id = source_canvas_text_asset_id(node)?;

    for edge in incoming_edges(document, node.id) {
        let source = source_node(document, edge.source_node_id)?;
        source_node_ids.push(source.id);
        if let Some(asset_id) = source_canvas_text_asset_id(source)?
            && canvas_text_asset_id.is_none()
        {
            canvas_text_asset_id = Some(asset_id);
        }
        if let Some(text) = source_text_value(source, document, checkpoints, consumer_label)? {
            source_parts.push(text);
        }
    }

    let text = source_parts
        .into_iter()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    Ok(CanvasTextSourceContext {
        text,
        canvas_text_asset_id,
        source_node_ids,
    })
}

pub fn source_text_value(
    node: &CanvasNodeRecord,
    document: &CanvasGraphRecordDocument,
    checkpoints: Option<&[WorkflowCheckpointSummary]>,
    consumer_label: &str,
) -> Result<Option<String>, String> {
    if let Some(value) = source_operation_checkpoint_output(checkpoints, node, consumer_label)? {
        return Ok(value
            .get("text")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string));
    }
    if let Some(asset_id) = source_canvas_text_asset_id(node)? {
        let asset = document
            .text_assets
            .iter()
            .find(|candidate| candidate.id == asset_id)
            .ok_or_else(|| {
                format!(
                    "画布节点 {} 引用的文本素材 {} 不在当前运行快照中",
                    node.id, asset_id
                )
            })?;
        return Ok(Some(asset.content.clone()));
    }
    Ok(canvas_config_string(&node.config_json, "content")
        .or_else(|| canvas_config_string(&node.config_json, "text"))
        .or_else(|| canvas_config_string(&node.config_json, "observed_text")))
}

pub fn first_canvas_text_asset_id(
    node: &CanvasNodeRecord,
    document: &CanvasGraphRecordDocument,
) -> Result<Option<i64>, String> {
    if let Some(id) = source_canvas_text_asset_id(node)? {
        return Ok(Some(id));
    }
    for edge in incoming_edges(document, node.id) {
        if let Some(id) = source_canvas_text_asset_id(source_node(document, edge.source_node_id)?)?
        {
            return Ok(Some(id));
        }
    }
    Ok(None)
}
