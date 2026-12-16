use a4n_domain::canvas::{CanvasEdgeRecord, CanvasGraphRecord, CanvasNodeRecord};

use super::*;

#[test]
fn graph_plans_preserve_order_and_scope_even_when_nodes_have_results() {
    let now = Utc::now().naive_utc();
    let nodes = [
        (1, "TextInputNode", json!({"content": "用户修改后的输入"})),
        (
            2,
            "GenerateVideoNode",
            json!({"canvas_runtime_result": true, "generated_video_id": 91}),
        ),
        (3, "VideoOutputNode", json!({})),
        (4, "LlmTextNode", json!({})),
        (5, "TextNode", json!({})),
    ]
    .into_iter()
    .map(|(id, kind, config_json)| CanvasNodeRecord {
        id,
        graph_id: 10,
        node_kind: kind.into(),
        ref_type: None,
        ref_id: None,
        config_json,
        position_json: json!({}),
        state: "ready".into(),
        created_at: now,
        updated_at: now,
    })
    .collect();
    let edges = [(1, 2), (2, 3)]
        .into_iter()
        .map(|(source_node_id, target_node_id)| CanvasEdgeRecord {
            id: source_node_id,
            graph_id: 10,
            source_node_id,
            target_node_id,
            source_port: "output".into(),
            target_port: "input".into(),
            role: "context".into(),
            config_json: json!({}),
        })
        .collect();
    let document = CanvasGraphRecordDocument {
        graph: CanvasGraphRecord {
            id: 10,
            project_id: 20,
            name: "测试画布".into(),
            graph_kind: "video_studio".into(),
            version: 1,
            viewport_json: None,
            created_at: now,
            updated_at: now,
        },
        nodes,
        edges,
        text_assets: vec![],
    };

    let full = begin_plan(&document, None, None).unwrap();
    use CanvasGraphNodeExecutionKind::{GenerateVideo, LlmText, VideoOutput};
    assert_eq!(
        full.runnable_nodes,
        [
            CanvasPlannedNode {
                id: 4,
                kind: LlmText
            },
            CanvasPlannedNode {
                id: 2,
                kind: GenerateVideo
            },
            CanvasPlannedNode {
                id: 3,
                kind: VideoOutput
            },
        ],
    );
    assert_eq!(full.next_step_key.as_deref(), Some("canvas_node:4"));
    let target = begin_plan(&document, Some(3), None).unwrap();
    assert_eq!(target.runnable_nodes, full.runnable_nodes[1..]);
    assert_eq!(target.mode, "run_to_node");
    assert!(
        begin_plan(&document, Some(2), None)
            .unwrap_err()
            .message()
            .contains("输出节点")
    );
    assert!(
        begin_plan(&document, Some(999), None)
            .unwrap_err()
            .message()
            .contains("画布节点不存在")
    );
    assert!(
        begin_plan(&document, None, Some(5))
            .unwrap_err()
            .message()
            .contains("节点类型不支持执行")
    );
}
