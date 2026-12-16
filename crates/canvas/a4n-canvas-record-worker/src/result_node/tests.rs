use a4n_domain::canvas::CanvasGraphRecordDocument;
use serde_json::json;

use super::{
    canvas_probe_observation_patch,
    input::{CanvasOutputDataType, collect_canvas_output_value, validate_canvas_output_value},
};

#[test]
fn canvas_output_input_reads_connected_refs_and_rejects_hidden_config() {
    let mut image_source = test_node(1, "ImageInputNode", json!({"generated_image_id": 999}));
    image_source.ref_type = Some("generated_image".to_string());
    image_source.ref_id = Some(91);
    let output_node = test_node(2, "ImageOutputNode", json!({}));
    let document = test_document(
        vec![image_source, output_node.clone()],
        vec![test_edge(1, 2, "image", "image")],
    );

    let output = collect_canvas_output_value(
        &output_node,
        &document,
        None,
        CanvasOutputDataType::Image,
        "ImageOutputNode",
        false,
    )
    .expect("图片输出输入应解析成功");

    assert_eq!(output.generated_image_id, Some(91));
    assert_eq!(output.source_node_ids, vec![1]);

    let hidden_source = test_node(3, "ImageInputNode", json!({"generated_image_id": 92}));
    let hidden_output = test_node(4, "ImageOutputNode", json!({}));
    let hidden_document = test_document(
        vec![hidden_source, hidden_output.clone()],
        vec![test_edge(3, 4, "image", "image")],
    );
    let hidden = collect_canvas_output_value(
        &hidden_output,
        &hidden_document,
        None,
        CanvasOutputDataType::Image,
        "ImageOutputNode",
        false,
    )
    .expect("隐藏 config 不应作为输出值");
    let error =
        validate_canvas_output_value(&hidden, CanvasOutputDataType::Image, "ImageOutputNode")
            .expect_err("隐藏 config 必须被拒绝");
    assert!(error.contains("缺少图片输入"));
}

#[test]
fn canvas_output_input_requires_current_workflow_checkpoint_for_operation_source() {
    let source = test_node(1, "ImageProbeNode", json!({"media_asset_id": 91}));
    let output_node = test_node(2, "ImageOutputNode", json!({}));
    let document = test_document(
        vec![source, output_node.clone()],
        vec![test_edge(1, 2, "image", "image")],
    );

    let error = collect_canvas_output_value(
        &output_node,
        &document,
        None,
        CanvasOutputDataType::Image,
        "ImageOutputNode",
        false,
    )
    .expect_err("未运行的操作节点不能回落到 config");
    assert!(error.contains("当前 workflow checkpoint"));

    let checkpoint = test_checkpoint(31, 1, json!({"media_asset_id": 91}));
    let output = collect_canvas_output_value(
        &output_node,
        &document,
        Some(&[checkpoint]),
        CanvasOutputDataType::Image,
        "ImageOutputNode",
        false,
    )
    .expect("当前 workflow checkpoint 应可作为输出输入");
    assert_eq!(output.media_asset_id, Some(91));
}

#[test]
fn canvas_output_hidden_video_and_audio_config_is_rejected() {
    let video_source = test_node(
        1,
        "VideoInputNode",
        json!({"generated_video_id": 91, "video_id": 92}),
    );
    let video_output = test_node(2, "VideoOutputNode", json!({}));
    let video_document = test_document(
        vec![video_source, video_output.clone()],
        vec![test_edge(1, 2, "video", "video")],
    );
    let output = collect_canvas_output_value(
        &video_output,
        &video_document,
        None,
        CanvasOutputDataType::Video,
        "VideoOutputNode",
        true,
    )
    .expect("隐藏视频 config 不应成为输出值");
    assert_eq!(output.generated_video_id, None);

    let audio_source = test_node(3, "AudioInputNode", json!({"media_asset_id": 93}));
    let audio_output = test_node(4, "AudioOutputNode", json!({}));
    let audio_document = test_document(
        vec![audio_source, audio_output.clone()],
        vec![test_edge(3, 4, "audio", "audio")],
    );
    let output = collect_canvas_output_value(
        &audio_output,
        &audio_document,
        None,
        CanvasOutputDataType::Audio,
        "AudioOutputNode",
        false,
    )
    .expect("隐藏音频 config 不应成为输出值");
    let error =
        validate_canvas_output_value(&output, CanvasOutputDataType::Audio, "AudioOutputNode")
            .expect_err("隐藏 media_asset_id 必须被拒绝");
    assert!(error.contains("缺少音频输入"));
}

#[test]
fn canvas_video_output_only_consumes_video_target_port() {
    let mut source = test_node(1, "VideoInputNode", json!({}));
    source.ref_type = Some("generated_video".to_string());
    source.ref_id = Some(91);
    let output_node = test_node(2, "VideoOutputNode", json!({}));
    let wrong_port = test_document(
        vec![source.clone(), output_node.clone()],
        vec![test_edge(1, 2, "video", "context")],
    );
    let output = collect_canvas_output_value(
        &output_node,
        &wrong_port,
        None,
        CanvasOutputDataType::Video,
        "VideoOutputNode",
        true,
    )
    .expect("非 video 端口应被忽略");
    assert_eq!(output.generated_video_id, None);

    let video_port = test_document(
        vec![source, output_node.clone()],
        vec![test_edge(1, 2, "video", "video")],
    );
    let output = collect_canvas_output_value(
        &output_node,
        &video_port,
        None,
        CanvasOutputDataType::Video,
        "VideoOutputNode",
        true,
    )
    .expect("video 端口应被读取");
    assert_eq!(output.generated_video_id, Some(91));
}

#[test]
fn canvas_probe_node_types_are_canonical() {
    assert_eq!(
        CanvasOutputDataType::from_node_kind("TextProbeNode").unwrap(),
        CanvasOutputDataType::Text
    );
    assert_eq!(
        CanvasOutputDataType::from_node_kind("ImageProbeNode").unwrap(),
        CanvasOutputDataType::Image
    );
    assert_eq!(
        CanvasOutputDataType::from_node_kind("VideoProbeNode").unwrap(),
        CanvasOutputDataType::Video
    );
    assert_eq!(
        CanvasOutputDataType::from_node_kind("AudioProbeNode").unwrap(),
        CanvasOutputDataType::Audio
    );
    assert!(CanvasOutputDataType::from_node_kind("UnknownProbeNode").is_err());
}

#[test]
fn canvas_probe_observation_patch_projects_only_canonical_fields() {
    let patch = canvas_probe_observation_patch(
        &json!({
            "data_type": "video",
            "generated_video_id": 91,
            "file_path": "video.mp4",
            "thumbnail_path": "video.jpg",
            "duration_secs": 3.5,
            "ignored": "value",
        }),
        &[1, 2],
    );

    assert_eq!(patch["observed_data_type"], json!("video"));
    assert_eq!(patch["generated_video_id"], json!(91));
    assert_eq!(patch["source_node_ids"], json!([1, 2]));
    assert!(patch.get("ignored").is_none());
}

fn test_document(
    nodes: Vec<a4n_domain::canvas::CanvasNodeRecord>,
    edges: Vec<a4n_domain::canvas::CanvasEdgeRecord>,
) -> CanvasGraphRecordDocument {
    let now = chrono::Utc::now().naive_utc();
    CanvasGraphRecordDocument {
        graph: a4n_domain::canvas::CanvasGraphRecord {
            id: 10,
            project_id: 20,
            name: "测试画布".to_string(),
            graph_kind: "video_studio".to_string(),
            version: 1,
            viewport_json: None,
            created_at: now,
            updated_at: now,
        },
        nodes,
        edges,
        text_assets: Vec::new(),
    }
}

fn test_node(
    id: i64,
    kind: &str,
    config_json: serde_json::Value,
) -> a4n_domain::canvas::CanvasNodeRecord {
    let now = chrono::Utc::now().naive_utc();
    a4n_domain::canvas::CanvasNodeRecord {
        id,
        graph_id: 10,
        node_kind: kind.to_string(),
        ref_type: None,
        ref_id: None,
        config_json,
        position_json: json!({"x": 0, "y": 0}),
        state: "ready".to_string(),
        created_at: now,
        updated_at: now,
    }
}

fn test_edge(
    source_node_id: i64,
    target_node_id: i64,
    source_port: &str,
    target_port: &str,
) -> a4n_domain::canvas::CanvasEdgeRecord {
    a4n_domain::canvas::CanvasEdgeRecord {
        id: source_node_id * 100 + target_node_id,
        graph_id: 10,
        source_node_id,
        target_node_id,
        source_port: source_port.to_string(),
        target_port: target_port.to_string(),
        role: "context".to_string(),
        config_json: json!({}),
    }
}

fn test_checkpoint(
    workflow_run_id: i64,
    node_id: i64,
    artifacts_json: serde_json::Value,
) -> a4n_db::workflow::WorkflowCheckpointSummary {
    let now = chrono::Utc::now().to_rfc3339();
    a4n_db::workflow::WorkflowCheckpointSummary {
        id: node_id,
        workflow_run_id,
        step_key: format!("canvas_node:{node_id}"),
        step_order: 0,
        status: "completed".to_string(),
        input_fingerprint_sha256: None,
        input_fingerprint_json: None,
        checkpoint_json: None,
        artifacts_json: Some(artifacts_json),
        generation_run_ids_json: None,
        error_message: None,
        created_at: now,
        updated_at: chrono::Utc::now().to_rfc3339(),
        completed_at: Some(chrono::Utc::now().to_rfc3339()),
    }
}
