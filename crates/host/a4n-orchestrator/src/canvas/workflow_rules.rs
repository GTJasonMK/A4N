//! 画布工作流记录的持久化字段。

use a4n_domain::canvas::WORKFLOW_KIND_VIDEO_CANVAS_GRAPH;
use serde_json::Value;

use crate::workflow::{UpsertWorkflowRunInput, WORKFLOW_STATUS_RUNNING};

pub(crate) fn canvas_workflow_run_input(
    project_id: i64,
    graph_id: i64,
    mode: &str,
    business_key: String,
    input_fingerprint_json: Value,
    first_step_key: Option<String>,
) -> UpsertWorkflowRunInput {
    UpsertWorkflowRunInput {
        business_key,
        workflow_kind: WORKFLOW_KIND_VIDEO_CANVAS_GRAPH.to_string(),
        project_id: Some(project_id),
        root_project_id: Some(project_id),
        source_snapshot_id: None,
        scope_table: Some("canvas_graph".to_string()),
        scope_id: Some(graph_id),
        chapter_id: None,
        mode: Some(mode.to_string()),
        input_fingerprint_json: Some(input_fingerprint_json),
        status: WORKFLOW_STATUS_RUNNING.to_string(),
        current_step_key: first_step_key,
        active_task_id: None,
        can_resume: true,
        resume_block_reason: None,
        error_message: None,
    }
}

/// 构造画布节点独立 run begin 输入（status=RUNNING）。
pub fn canvas_node_step_workflow_run_input(
    project_id: i64,
    graph_id: i64,
    mode: &str,
    step_key: &str,
    input_fingerprint_json: Value,
) -> Result<UpsertWorkflowRunInput, String> {
    if project_id <= 0 {
        return Err("项目 ID 必须大于 0".to_string());
    }
    if graph_id <= 0 {
        return Err("画布 graph_id 必须大于 0".to_string());
    }
    if mode.trim().is_empty() {
        return Err("画布 mode 不能为空".to_string());
    }
    if step_key.trim().is_empty() {
        return Err("画布 step_key 不能为空".to_string());
    }
    Ok(canvas_workflow_run_input(
        project_id,
        graph_id,
        mode,
        format!("{WORKFLOW_KIND_VIDEO_CANVAS_GRAPH}:{graph_id}:{mode}:{step_key}"),
        input_fingerprint_json,
        Some(step_key.to_string()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rejects_invalid_graph_id() {
        assert!(
            canvas_node_step_workflow_run_input(2, 0, "full", "canvas_node:1", json!({})).is_err()
        );
    }

    #[test]
    fn builds_graph_running_input() {
        let input = canvas_node_step_workflow_run_input(
            2,
            3,
            "full_graph",
            "canvas_node:1",
            json!({"a": 1}),
        )
        .unwrap();
        assert_eq!(input.workflow_kind, WORKFLOW_KIND_VIDEO_CANVAS_GRAPH);
        assert_eq!(input.status, WORKFLOW_STATUS_RUNNING);
        assert!(input.business_key.contains("full_graph"));
    }
}
