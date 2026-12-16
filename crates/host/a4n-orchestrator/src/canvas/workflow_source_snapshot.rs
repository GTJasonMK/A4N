use a4n_canvas_contract::source_text::canvas_document_with_text_snapshot;
use a4n_db::canvas::CanvasGraphRecordDocument;
use a4n_error::AppError;

use crate::OrchestratorContext;

impl OrchestratorContext {
    pub(crate) async fn canvas_document_with_workflow_text_asset_snapshot(
        &self,
        document: &CanvasGraphRecordDocument,
        workflow_run_id: Option<i64>,
        node_id: i64,
    ) -> Result<CanvasGraphRecordDocument, AppError> {
        let run = match workflow_run_id {
            Some(id) => Some(self.workflow_run_summary(id).await?),
            None => None,
        };
        canvas_document_with_text_snapshot(document.clone(), run.as_ref(), node_id)
            .map_err(AppError::InvalidArgument)
    }
}

#[cfg(test)]
mod tests {
    use a4n_canvas_contract::source_text::source_text_value;
    use a4n_db::canvas::CanvasGraphRecordDocument;
    use a4n_domain::canvas::{
        CanvasEdgeRecord, CanvasGraphRecord, CanvasNodeRecord, CanvasTextAssetRecord,
        canvas_source_snapshot_node_ids, validate_canvas_text_asset_snapshot,
    };
    use chrono::Utc;
    use serde_json::json;
    use std::collections::BTreeSet;

    fn document(content: &str, version: i32) -> CanvasGraphRecordDocument {
        let now = Utc::now().naive_utc();
        CanvasGraphRecordDocument {
            graph: CanvasGraphRecord {
                id: 10,
                project_id: 20,
                name: "测试画布".to_string(),
                graph_kind: "video_studio".to_string(),
                version: 1,
                viewport_json: None,
                created_at: now,
                updated_at: now,
            },
            nodes: vec![
                CanvasNodeRecord {
                    id: 1,
                    graph_id: 10,
                    node_kind: "TextInputNode".to_string(),
                    ref_type: Some("canvas_text_asset".to_string()),
                    ref_id: Some(30),
                    config_json: json!({}),
                    position_json: json!({"x": 0, "y": 0}),
                    state: "ready".to_string(),
                    created_at: now,
                    updated_at: now,
                },
                CanvasNodeRecord {
                    id: 2,
                    graph_id: 10,
                    node_kind: "LlmTextNode".to_string(),
                    ref_type: None,
                    ref_id: None,
                    config_json: json!({}),
                    position_json: json!({"x": 1, "y": 0}),
                    state: "ready".to_string(),
                    created_at: now,
                    updated_at: now,
                },
                CanvasNodeRecord {
                    id: 3,
                    graph_id: 10,
                    node_kind: "TextInputNode".to_string(),
                    ref_type: None,
                    ref_id: None,
                    config_json: json!({"content": "未引用"}),
                    position_json: json!({"x": 5, "y": 0}),
                    state: "ready".to_string(),
                    created_at: now,
                    updated_at: now,
                },
            ],
            edges: vec![CanvasEdgeRecord {
                id: 12,
                graph_id: 10,
                source_node_id: 1,
                source_port: "text".to_string(),
                target_node_id: 2,
                target_port: "input".to_string(),
                role: "context".to_string(),
                config_json: json!({}),
            }],
            text_assets: vec![
                CanvasTextAssetRecord {
                    id: 30,
                    project_id: 20,
                    title: "脚本".to_string(),
                    text_kind: "script".to_string(),
                    content: content.to_string(),
                    content_hash: a4n_domain::source_text_hash(content),
                    current_version: version,
                    versions: Vec::new(),
                    created_at: now,
                    updated_at: now,
                },
                CanvasTextAssetRecord {
                    id: 31,
                    project_id: 20,
                    title: "未引用".to_string(),
                    text_kind: "script".to_string(),
                    content: "不应进入快照".to_string(),
                    content_hash: "unused".to_string(),
                    current_version: 1,
                    versions: Vec::new(),
                    created_at: now,
                    updated_at: now,
                },
            ],
        }
    }

    #[test]
    fn workflow_snapshot_keeps_the_captured_text_after_the_source_changes() {
        let original = document("第一版正文", 1);
        let source_nodes = canvas_source_snapshot_node_ids(&original, Some(2)).unwrap();
        let raw_snapshot = json!([original.text_assets[0]]);
        let current = document("第二版正文", 2);

        let restored =
            validate_canvas_text_asset_snapshot(Some(&raw_snapshot), &current, &source_nodes)
                .unwrap();

        assert_eq!(restored[0].current_version, 1);
        assert_eq!(restored[0].content, "第一版正文");
        let source_node = current
            .nodes
            .iter()
            .find(|node| node.id == 1)
            .expect("文本输入节点应存在");
        let mut pinned_document = current.clone();
        pinned_document.text_assets = restored;
        assert_eq!(
            source_text_value(source_node, &pinned_document, None, "LlmTextNode")
                .unwrap()
                .as_deref(),
            Some("第一版正文")
        );
    }

    #[test]
    fn old_workflows_can_resume_only_when_their_pending_source_has_no_asset() {
        let document = document("第一版正文", 1);
        let source_nodes = canvas_source_snapshot_node_ids(&document, Some(2)).unwrap();
        let error = validate_canvas_text_asset_snapshot(None, &document, &source_nodes)
            .expect_err("缺少来源快照必须阻止继续运行");
        assert!(error.contains("缺少不可变文本素材快照"));

        let unrelated_nodes = BTreeSet::from([3]);
        assert!(
            validate_canvas_text_asset_snapshot(None, &document, &unrelated_nodes)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn referenced_asset_does_not_fall_back_to_inline_text_when_missing_from_snapshot() {
        let mut document = document("第一版正文", 1);
        document.nodes[0].config_json = json!({"content": "旧的内嵌文本"});
        document.text_assets.clear();
        let source_node = &document.nodes[0];

        let error = source_text_value(source_node, &document, None, "LlmTextNode")
            .expect_err("缺少素材快照时应报错，而不是回退到内嵌文本");
        assert!(error.contains("不在当前运行快照中"));
    }
}
