use super::*;
use serde_json::json;

#[test]
fn canvas_image_input_uses_graph_sources_and_rejects_unresolved_config() {
    let now = chrono::Utc::now().naive_utc();
    let graph = a4n_domain::canvas::CanvasGraphRecord {
        id: 1,
        project_id: 2,
        name: "测试".to_string(),
        graph_kind: "video_studio".to_string(),
        version: 1,
        viewport_json: None,
        created_at: now,
        updated_at: now,
    };
    let source = a4n_domain::canvas::CanvasNodeRecord {
        id: 10,
        graph_id: 1,
        node_kind: "TextInputNode".to_string(),
        ref_type: None,
        ref_id: None,
        config_json: json!({"content": "画布图片提示词"}),
        position_json: json!({"x": 0, "y": 0}),
        state: "idle".to_string(),
        created_at: now,
        updated_at: now,
    };
    let image = a4n_domain::canvas::CanvasNodeRecord {
        id: 11,
        graph_id: 1,
        node_kind: "GenerateImageNode".to_string(),
        ref_type: None,
        ref_id: None,
        config_json: json!({"image_config_id": 7, "config_id": 99, "prompt": "隐藏提示词", "width": 1024, "height": 576}),
        position_json: json!({"x": 0, "y": 0}),
        state: "idle".to_string(),
        created_at: now,
        updated_at: now,
    };
    let document = CanvasGraphRecordDocument {
        graph,
        nodes: vec![source, image.clone()],
        edges: vec![a4n_domain::canvas::CanvasEdgeRecord {
            id: 1,
            graph_id: 1,
            source_node_id: 10,
            target_node_id: image.id,
            source_port: "text".to_string(),
            target_port: "text".to_string(),
            role: "context".to_string(),
            config_json: json!({}),
        }],
        text_assets: Vec::new(),
    };

    let input =
        build_canvas_image_node_input(&image, &document, None).expect("图片节点输入应构造成功");

    assert_eq!(input.prompt, "画布图片提示词");
    assert_eq!(input.config_id, Some(7));
    assert_eq!(input.source_node_ids, vec![10]);

    let mut unresolved_provider = image;
    unresolved_provider.config_json = json!({
        "a4n_provider_slot_unresolved": true,
        "image_config_id": 7,
        "width": 1024,
        "height": 576,
    });
    let provider_error = build_canvas_image_node_input(&unresolved_provider, &document, None)
        .expect_err("未绑定的图片 Provider 必须在输入构造阶段失败");
    assert!(provider_error.contains("缺少可用的 图片 模型配置"));
}

#[test]
fn canvas_image_input_rejects_inline_prompt_and_unresolved_operation_source() {
    let now = chrono::Utc::now().naive_utc();
    let graph = a4n_domain::canvas::CanvasGraphRecord {
        id: 1,
        project_id: 2,
        name: "测试".to_string(),
        graph_kind: "video_studio".to_string(),
        version: 1,
        viewport_json: None,
        created_at: now,
        updated_at: now,
    };
    let image = a4n_domain::canvas::CanvasNodeRecord {
        id: 11,
        graph_id: 1,
        node_kind: "GenerateImageNode".to_string(),
        ref_type: None,
        ref_id: None,
        config_json: json!({"prompt": "隐藏提示词", "width": 1024, "height": 576}),
        position_json: json!({"x": 0, "y": 0}),
        state: "idle".to_string(),
        created_at: now,
        updated_at: now,
    };
    let empty = CanvasGraphRecordDocument {
        graph: graph.clone(),
        nodes: vec![image.clone()],
        edges: Vec::new(),
        text_assets: Vec::new(),
    };
    let inline_error = build_canvas_image_node_input(&image, &empty, None)
        .expect_err("内联 prompt 不能作为操作输入");
    assert!(inline_error.contains("缺少 prompt 输入"));

    let source = a4n_domain::canvas::CanvasNodeRecord {
        id: 10,
        node_kind: "RenderTextNode".to_string(),
        config_json: json!({"content": "旧结果"}),
        ..image.clone()
    };
    let unresolved = CanvasGraphRecordDocument {
        graph,
        nodes: vec![source, image.clone()],
        edges: vec![a4n_domain::canvas::CanvasEdgeRecord {
            id: 1,
            graph_id: 1,
            source_node_id: 10,
            target_node_id: image.id,
            source_port: "text".to_string(),
            target_port: "text".to_string(),
            role: "context".to_string(),
            config_json: json!({}),
        }],
        text_assets: Vec::new(),
    };
    let checkpoint_error = build_canvas_image_node_input(&image, &unresolved, None)
        .expect_err("未运行的上游操作节点必须失败");
    assert!(checkpoint_error.contains("当前 workflow checkpoint"));
}

#[test]
fn video_input_mode_requires_canonical_value() {
    assert!(
        generate_video_input_mode(None)
            .expect_err("缺少 input_mode 必须失败")
            .contains("缺少 input_mode")
    );
}

#[test]
fn text_only_mode_rejects_image_sources() {
    assert!(
        validate_generate_video_image_inputs(GenerateVideoInputMode::TextOnly, Some(1), None, &[],)
            .is_err()
    );
}

#[test]
fn unknown_mode_is_rejected() {
    assert!(generate_video_input_mode(Some(&json!("unknown"))).is_err());
}

#[test]
fn assembly_input_orders_connected_clips_and_rejects_hidden_sources() {
    use a4n_canvas_contract::editing_node::{CanvasAssembleVideoNodeInput, CanvasEditingNodeInput};
    use a4n_domain::canvas::{CanvasEdgeRecord, CanvasGraphRecord, CanvasNodeRecord};

    let now = chrono::Utc::now().naive_utc();
    let graph = CanvasGraphRecord {
        id: 10,
        project_id: 20,
        name: "测试画布".into(),
        graph_kind: "video_studio".into(),
        version: 1,
        viewport_json: None,
        created_at: now,
        updated_at: now,
    };
    let source = |id, video_id| CanvasNodeRecord {
        id,
        graph_id: 10,
        node_kind: "VideoInputNode".into(),
        ref_type: Some("generated_video".into()),
        ref_id: Some(video_id),
        config_json: json!({}),
        position_json: json!({"x": 0, "y": 0}),
        state: "ready".into(),
        created_at: now,
        updated_at: now,
    };
    let mut assemble = CanvasNodeRecord {
        id: 2,
        graph_id: 10,
        node_kind: "AssembleVideoNode".into(),
        ref_type: None,
        ref_id: None,
        config_json: json!({"title": "组装预览"}),
        position_json: json!({"x": 1, "y": 0}),
        state: "ready".into(),
        created_at: now,
        updated_at: now,
    };
    let edge = |id, source_node_id, order_index| CanvasEdgeRecord {
        id,
        graph_id: 10,
        source_node_id,
        target_node_id: 2,
        source_port: "video".into(),
        target_port: "clip".into(),
        role: "assembly_clip".into(),
        config_json: json!({"order_index": order_index}),
    };
    let document = CanvasGraphRecordDocument {
        graph,
        nodes: vec![source(1, 91), assemble.clone(), source(3, 92)],
        edges: vec![edge(1, 1, 2), edge(2, 3, 1)],
        text_assets: Vec::new(),
    };
    let input = editing_input::build_canvas_editing_node_input(&assemble, &document, None).unwrap();
    assert_eq!(
        input,
        CanvasEditingNodeInput::AssembleVideo(CanvasAssembleVideoNodeInput {
            video_ids: vec![92, 91],
            title: Some("组装预览".into()),
            canvas_text_asset_id: None,
            source_node_ids: vec![3, 1],
        })
    );
    assemble.config_json = json!({"video_ids": [91]});
    let error =
        editing_input::build_canvas_editing_node_input(&assemble, &document, None).unwrap_err();
    assert!(error.contains("不支持 config_json.video_ids"));
}
