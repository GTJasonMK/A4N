use super::*;
use a4n_db_models::models::canvas::{canvas_edge, canvas_node};
use chrono::Utc;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::{Value, json};

use crate::canvas::CanvasDbError;

fn node(ref_type: Option<&str>, ref_id: Option<i64>) -> CanvasNodeRecordInput {
    node_with_kind("ImageInputNode", "node-1", ref_type, ref_id, json!({}))
}

fn node_with_kind(
    node_kind: &str,
    client_id: &str,
    ref_type: Option<&str>,
    ref_id: Option<i64>,
    config_json: Value,
) -> CanvasNodeRecordInput {
    CanvasNodeRecordInput {
        client_id: client_id.to_string(),
        node_kind: node_kind.to_string(),
        ref_type: ref_type.map(str::to_string),
        ref_id,
        config_json: Some(config_json),
        position_json: json!({"x": 0, "y": 0}),
        state: None,
    }
}

fn graph_input(
    nodes: Vec<CanvasNodeRecordInput>,
    edges: Vec<CanvasEdgeRecordInput>,
) -> CanvasGraphRecordInput {
    CanvasGraphRecordInput {
        id: None,
        expected_version: None,
        name: Some("测试画布".to_string()),
        graph_kind: Some(GRAPH_KIND_VIDEO_STUDIO.to_string()),
        viewport_json: None,
        nodes,
        edges,
    }
}

fn typed_edge(
    source: &str,
    target: &str,
    source_port: &str,
    target_port: &str,
    role: &str,
) -> CanvasEdgeRecordInput {
    CanvasEdgeRecordInput {
        source_client_id: source.to_string(),
        target_client_id: target.to_string(),
        source_port: source_port.to_string(),
        target_port: target_port.to_string(),
        role: role.to_string(),
        config_json: None,
    }
}

fn assemble_clip_edge(source: &str, target: &str, order_index: i64) -> CanvasEdgeRecordInput {
    CanvasEdgeRecordInput {
        config_json: Some(json!({
            "order_index": order_index
        })),
        ..typed_edge(source, target, "video", "clip", "assembly_clip")
    }
}

#[tokio::test]
async fn rebinding_an_imported_model_clears_only_its_unresolved_marker() {
    let db = a4n_migration::test_support::connect_test_database().await;
    let project = crate::project::create_canvas_project_record(
        &db,
        1,
        crate::project::CreateCanvasProjectParams {
            title: "重新绑定账号模型".into(),
            description: String::new(),
        },
    )
    .await
    .unwrap();
    let cases = [
        ("LlmTextNode", "llm_config_id", Some(-1)),
        ("GenerateImageNode", "image_config_id", Some(7)),
        ("GenerateVideoNode", "video_config_id", Some(8)),
        ("LlmTextNode", "llm_config_id", None),
        ("LlmTextNode", "llm_config_id", Some(0)),
    ];
    let nodes = cases
        .iter()
        .enumerate()
        .map(|(index, (kind, key, id))| {
            let mut config =
                json!({"a4n_provider_slot_unresolved": true, "instruction": "preserved"});
            if let Some(id) = id {
                config[*key] = json!(id);
            }
            node_with_kind(kind, &format!("node-{index}"), None, None, config)
        })
        .collect();
    let saved = save_canvas_graph_record(
        &db,
        project.id,
        graph_input(nodes, vec![]),
        Utc::now().naive_utc(),
    )
    .await
    .unwrap();
    for (node, (_, _, id)) in saved.document.nodes.iter().zip(cases) {
        let bound = id.is_some_and(|id| id == -1 || id > 0);
        assert_eq!(
            node.config_json
                .get("a4n_provider_slot_unresolved")
                .is_none(),
            bound
        );
        assert_eq!(node.config_json["instruction"], "preserved");
    }
}

#[tokio::test]
async fn media_inputs_read_current_reference_metadata_without_persisting_copies() {
    use a4n_db_models::models::{
        ai::{generated_image, generated_video},
        media::media_asset,
    };
    use sea_orm::{ActiveModelTrait, Set};

    let db = a4n_migration::test_support::connect_test_database().await;
    let project = crate::project::create_canvas_project_record(
        &db,
        1,
        crate::project::CreateCanvasProjectParams {
            title: "画布输入资源属性".to_string(),
            description: String::new(),
        },
    )
    .await
    .unwrap();
    let now = Utc::now().naive_utc();
    let image = generated_image::ActiveModel {
        project_id: Set(project.id),
        image_type: Set("canvas".to_string()),
        file_path: Set("current.png".to_string()),
        prompt: Set("image".to_string()),
        model: Set("test".to_string()),
        width: Set(320),
        height: Set(200),
        file_size: Set(Some(100)),
        is_favorite: Set(false),
        created_at: Set(now),
        ..Default::default()
    }
    .insert(&db)
    .await
    .unwrap();
    let video = generated_video::ActiveModel {
        project_id: Set(project.id),
        video_type: Set(a4n_domain::video_workflow::VIDEO_TYPE_CANVAS.to_string()),
        file_path: Set(Some("current.mp4".to_string())),
        prompt: Set("video".to_string()),
        model: Set("test".to_string()),
        width: Set(640),
        height: Set(360),
        duration_secs: Set(3.0),
        fps: Set(25),
        status: Set("completed".to_string()),
        is_favorite: Set(false),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&db)
    .await
    .unwrap();
    let audio = media_asset::ActiveModel {
        project_id: Set(project.id),
        root_project_id: Set(project.id),
        media_kind: Set("audio".to_string()),
        origin: Set("imported".to_string()),
        file_path: Set(Some("current.wav".to_string())),
        duration_secs: Set(Some(1.5)),
        status: Set("completed".to_string()),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&db)
    .await
    .unwrap();
    let mut nodes = [
        ("ImageInputNode", "generated_image", image.id),
        ("VideoInputNode", "generated_video", video.id),
        ("AudioInputNode", "media_asset", audio.id),
    ]
    .into_iter()
    .map(|(kind, ref_type, id)| {
        node_with_kind(
            kind,
            kind,
            Some(ref_type),
            Some(id),
            json!({
                "title": "authored", "file_path": "stale", "thumbnail_path": "stale",
                "duration_secs": 99, "width": 1, "generated_video_id": 999,
                "generated_image_id": 999, "media_asset_id": 999,
            }),
        )
    })
    .collect::<Vec<_>>();
    nodes.push(node_with_kind(
        "GenerateVideoNode",
        "generate",
        None,
        None,
        json!({"duration_secs": 6}),
    ));
    nodes.push(node_with_kind(
        "VideoInputNode",
        "missing",
        None,
        None,
        json!({
            "file_path": "deleted.mp4", "missing_reason": "deleted", "missing_ref_id": 99,
        }),
    ));
    nodes.last_mut().unwrap().state = Some("missing".to_string());
    let saved = save_canvas_graph_record(&db, project.id, graph_input(nodes, vec![]), now)
        .await
        .unwrap();
    let document = saved.document;
    let config = |id: &str| {
        &document
            .nodes
            .iter()
            .find(|n| n.id == saved.node_ids[id])
            .unwrap()
            .config_json
    };
    assert_eq!(config("ImageInputNode")["file_path"], "current.png");
    assert_eq!(config("ImageInputNode")["width"], 320);
    assert!(config("ImageInputNode").get("duration_secs").is_none());
    assert_eq!(config("VideoInputNode")["file_path"], "current.mp4");
    assert_eq!(config("VideoInputNode")["duration_secs"], 3.0);
    assert!(config("VideoInputNode")["thumbnail_path"].is_null());
    assert_eq!(config("AudioInputNode")["file_path"], "current.wav");
    assert_eq!(config("AudioInputNode")["duration_secs"], 1.5);
    assert_eq!(config("generate")["duration_secs"], 6);
    assert_eq!(config("missing")["missing_reason"], "deleted");
    assert!(config("missing").get("file_path").is_none());
    for id in ["ImageInputNode", "VideoInputNode", "AudioInputNode"] {
        let stored = canvas_node::Entity::find_by_id(saved.node_ids[id])
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.config_json, json!({"title": "authored"}));
    }

    // A legacy stored copy and a later resource update must not survive a fresh read.
    let node_id = document
        .nodes
        .iter()
        .find(|node| node.id == saved.node_ids["VideoInputNode"])
        .unwrap()
        .id;
    let mut input: canvas_node::ActiveModel = canvas_node::Entity::find_by_id(node_id)
        .one(&db)
        .await
        .unwrap()
        .unwrap()
        .into();
    input.config_json =
        Set(json!({"title": "authored", "file_path": "legacy.mp4", "duration_secs": 99}));
    input.update(&db).await.unwrap();
    let mut updated: generated_video::ActiveModel = video.into();
    updated.file_path = Set(Some("updated.mp4".to_string()));
    updated.duration_secs = Set(4.0);
    updated.update(&db).await.unwrap();
    let fresh = get_or_create_canvas_graph_record(&db, project.id, Some(document.graph.id), now)
        .await
        .unwrap();
    let video = fresh
        .nodes
        .iter()
        .find(|n| n.id == saved.node_ids["VideoInputNode"])
        .unwrap();
    assert_eq!(video.config_json["file_path"], "updated.mp4");
    assert_eq!(video.config_json["duration_secs"], 4.0);
    assert_eq!(video.config_json["title"], "authored");
}

#[tokio::test]
async fn canvas_graph_save_batches_nodes_and_edges_preserving_chain_order() {
    let db = a4n_migration::test_support::connect_test_database().await;
    let project = crate::project::create_canvas_project_record(
        &db,
        1,
        crate::project::CreateCanvasProjectParams {
            title: "画布拓扑批量保存".to_string(),
            description: String::new(),
        },
    )
    .await
    .unwrap();
    let nodes = (0..20)
        .map(|index| {
            node_with_kind(
                "LlmTextNode",
                &format!("node-{index}"),
                None,
                None,
                json!({}),
            )
        })
        .collect::<Vec<_>>();
    let edges = (1..20)
        .map(|index| {
            typed_edge(
                &format!("node-{}", index - 1),
                &format!("node-{index}"),
                "text",
                "input",
                "context",
            )
        })
        .collect::<Vec<_>>();

    let saved = save_canvas_graph_record(
        &db,
        project.id,
        graph_input(nodes, edges),
        Utc::now().naive_utc(),
    )
    .await
    .unwrap();

    let document = saved.document;
    for (index, node) in document.nodes.iter().enumerate() {
        assert_eq!(saved.node_ids[&format!("node-{index}")], node.id);
    }
    assert_eq!(document.nodes.len(), 20);
    assert_eq!(document.edges.len(), 19);
    for (index, edge) in document.edges.iter().enumerate() {
        assert_eq!(edge.source_node_id, document.nodes[index].id);
        assert_eq!(edge.target_node_id, document.nodes[index + 1].id);
    }

    let stored_nodes = canvas_node::Entity::find()
        .filter(canvas_node::Column::GraphId.eq(document.graph.id))
        .order_by_asc(canvas_node::Column::Id)
        .all(&db)
        .await
        .unwrap();
    let stored_edges = canvas_edge::Entity::find()
        .filter(canvas_edge::Column::GraphId.eq(document.graph.id))
        .order_by_asc(canvas_edge::Column::Id)
        .all(&db)
        .await
        .unwrap();
    assert_eq!(stored_nodes.len(), 20);
    assert_eq!(stored_edges.len(), 19);

    let mut edit = graph_input(
        document
            .nodes
            .iter()
            .map(|node| CanvasNodeRecordInput {
                client_id: node.id.to_string(),
                node_kind: node.node_kind.clone(),
                ref_type: node.ref_type.clone(),
                ref_id: node.ref_id,
                config_json: Some(node.config_json.clone()),
                position_json: node.position_json.clone(),
                state: Some(node.state.clone()),
            })
            .collect(),
        document
            .edges
            .iter()
            .map(|edge| CanvasEdgeRecordInput {
                source_client_id: edge.source_node_id.to_string(),
                target_client_id: edge.target_node_id.to_string(),
                source_port: edge.source_port.clone(),
                target_port: edge.target_port.clone(),
                role: edge.role.clone(),
                config_json: Some(edge.config_json.clone()),
            })
            .collect(),
    );
    edit.id = Some(document.graph.id);
    edit.expected_version = Some(document.graph.version);
    edit.nodes[7].config_json = Some(json!({"prompt": "只修改这个节点"}));
    let changed = save_canvas_graph_record(&db, project.id, edit, Utc::now().naive_utc())
        .await
        .unwrap();
    assert!(
        changed
            .node_ids
            .iter()
            .all(|(client_id, id)| client_id == &id.to_string())
    );
    let changed = changed.document;
    assert_eq!(
        changed.nodes.iter().map(|n| n.id).collect::<Vec<_>>(),
        document.nodes.iter().map(|n| n.id).collect::<Vec<_>>()
    );
    assert_eq!(changed.edges, document.edges);
    for (index, node) in changed.nodes.iter().enumerate() {
        if index == 7 {
            assert_eq!(node.config_json["prompt"], "只修改这个节点");
        } else {
            assert_eq!(node, &document.nodes[index]);
        }
    }
}

#[tokio::test]
async fn canvas_graph_save_rejects_stale_version_without_replacing_topology() {
    let db = a4n_migration::test_support::connect_test_database().await;
    let project = crate::project::create_canvas_project_record(
        &db,
        1,
        crate::project::CreateCanvasProjectParams {
            title: "画布版本冲突".to_string(),
            description: String::new(),
        },
    )
    .await
    .unwrap();
    let created = save_canvas_graph_record(
        &db,
        project.id,
        graph_input(
            vec![node_with_kind(
                "LlmTextNode",
                "initial",
                None,
                None,
                json!({}),
            )],
            Vec::new(),
        ),
        Utc::now().naive_utc(),
    )
    .await
    .unwrap()
    .document;

    let mut winning = graph_input(
        vec![node_with_kind(
            "LlmTextNode",
            "winner",
            None,
            None,
            json!({}),
        )],
        Vec::new(),
    );
    winning.id = Some(created.graph.id);
    winning.expected_version = Some(created.graph.version);
    winning.name = Some("胜出的保存".to_string());
    let saved = save_canvas_graph_record(&db, project.id, winning, Utc::now().naive_utc())
        .await
        .unwrap()
        .document;
    assert_eq!(saved.graph.version, 2);

    let mut stale = graph_input(Vec::new(), Vec::new());
    stale.id = Some(created.graph.id);
    stale.expected_version = Some(created.graph.version);
    stale.name = Some("过期保存".to_string());
    let error = save_canvas_graph_record(&db, project.id, stale, Utc::now().naive_utc())
        .await
        .expect_err("stale graph version must fail");
    assert!(matches!(
        error,
        CanvasDbError::VersionConflict {
            graph_id,
            expected_version: 1,
            current_version: 2,
        } if graph_id == created.graph.id
    ));

    let current = get_or_create_canvas_graph_record(
        &db,
        project.id,
        Some(created.graph.id),
        Utc::now().naive_utc(),
    )
    .await
    .unwrap();
    assert_eq!(current.graph.name, "胜出的保存");
    assert_eq!(current.graph.version, 2);
    assert_eq!(current.nodes.len(), 1);
}

#[test]
fn canvas_ref_shape_rejects_ref_id_without_ref_type() {
    let err = validate_canvas_record_node_ref_shape(&node(None, Some(1)))
        .expect_err("ref_id without ref_type must fail");

    assert!(err.to_string().contains("ref_type 为空"));
}

#[test]
fn canvas_ref_shape_rejects_unknown_ref_type() {
    let err = validate_canvas_record_node_ref_shape(&node(Some("old_media"), Some(1)))
        .expect_err("unknown ref_type must fail");

    assert!(err.to_string().contains("未知画布节点引用类型"));
}

#[test]
fn canvas_ref_shape_requires_id_for_project_owned_refs() {
    let err = validate_canvas_record_node_ref_shape(&node(Some("generated_image"), None))
        .expect_err("project-owned ref must have an id");

    assert!(err.to_string().contains("必须设置 ref_id"));
}

#[test]
fn canvas_ref_shape_accepts_inline_without_id_and_config_with_positive_id() {
    let inline = validate_canvas_record_node_ref_shape(&node(Some("inline"), None))
        .expect("inline without ref_id should be valid");
    let config = validate_canvas_record_node_ref_shape(&node(Some("config"), Some(12)))
        .expect("config can carry a positive config id");

    assert_eq!(inline, Some(CanvasNodeRefKind::Inline));
    assert_eq!(config, Some(CanvasNodeRefKind::Config));
}

#[test]
fn canvas_config_node_edges_are_not_part_of_four_type_contract() {
    let config = node_with_kind(
        "ConfigNode",
        "cfg",
        None,
        None,
        json!({
            "config_type": "image",
            "config_id": 7
        }),
    );
    let image = node_with_kind("GenerateImageNode", "image", None, None, json!({}));

    let err = validate_canvas_graph_record_input(&graph_input(
        vec![config, image],
        vec![typed_edge(
            "cfg",
            "image",
            "image_config",
            "config",
            "config",
        )],
    ))
    .expect_err("ConfigNode edges are no longer accepted");

    assert!(err.to_string().contains("端口不匹配"));
}

#[test]
fn canvas_edge_contract_rejects_legacy_output_input_fallback() {
    let text = node_with_kind("TextInputNode", "text", Some("inline"), None, json!({}));
    let render = node_with_kind("RenderTextNode", "render", None, None, json!({}));

    let err = validate_canvas_graph_record_input(&graph_input(
        vec![text, render],
        vec![typed_edge("text", "render", "output", "input", "context")],
    ))
    .expect_err("generic output/input edge must not be accepted");

    assert!(err.to_string().contains("端口不匹配"));
}

#[test]
fn canvas_edge_contract_accepts_documented_text_ports() {
    let text = node_with_kind("TextInputNode", "text", Some("inline"), None, json!({}));
    let render = node_with_kind("RenderTextNode", "render", None, None, json!({}));
    validate_canvas_graph_record_input(&graph_input(
        vec![text, render],
        vec![typed_edge("text", "render", "text", "input", "context")],
    ))
    .expect("documented text -> render text edge should be accepted");
}

#[test]
fn canvas_edge_contract_accepts_text_producers_for_generation_nodes() {
    for source_kind in ["TextInputNode", "RenderTextNode", "LlmTextNode"] {
        for target_kind in ["GenerateImageNode", "GenerateVideoNode"] {
            let source = node_with_kind(source_kind, "source", Some("inline"), None, json!({}));
            let target = node_with_kind(target_kind, "target", None, None, json!({}));

            validate_canvas_graph_record_input(&graph_input(
                vec![source, target],
                vec![typed_edge("source", "target", "text", "text", "context")],
            ))
            .unwrap_or_else(|err| {
                panic!("{source_kind}.text -> {target_kind}.text should be accepted: {err}")
            });
        }
    }
}

#[test]
fn canvas_edge_contract_accepts_probe_passthrough_nodes() {
    let text = node_with_kind("TextInputNode", "text", Some("inline"), None, json!({}));
    let text_probe = node_with_kind("TextProbeNode", "text_probe", None, None, json!({}));
    let image = node_with_kind(
        "ImageInputNode",
        "image",
        Some("media_asset"),
        Some(1),
        json!({}),
    );
    let image_probe = node_with_kind("ImageProbeNode", "image_probe", None, None, json!({}));
    let video = node_with_kind(
        "VideoInputNode",
        "video",
        Some("media_asset"),
        Some(2),
        json!({}),
    );
    let video_probe = node_with_kind("VideoProbeNode", "video_probe", None, None, json!({}));
    let audio = node_with_kind(
        "AudioInputNode",
        "audio",
        Some("media_asset"),
        Some(3),
        json!({}),
    );
    let audio_probe = node_with_kind("AudioProbeNode", "audio_probe", None, None, json!({}));
    let image_gen = node_with_kind("GenerateImageNode", "image_gen", None, None, json!({}));
    let video_gen = node_with_kind("GenerateVideoNode", "video_gen", None, None, json!({}));
    let trim = node_with_kind("TrimVideoNode", "trim", None, None, json!({}));
    let audio_output = node_with_kind("AudioOutputNode", "audio_output", None, None, json!({}));

    validate_canvas_graph_record_input(&graph_input(
        vec![
            text,
            text_probe,
            image,
            image_probe,
            video,
            video_probe,
            audio,
            audio_probe,
            image_gen,
            video_gen,
            trim,
            audio_output,
        ],
        vec![
            typed_edge("text", "text_probe", "text", "text", "context"),
            typed_edge("text_probe", "image_gen", "text", "text", "context"),
            typed_edge("image", "image_probe", "image", "image", "context"),
            typed_edge(
                "image_probe",
                "video_gen",
                "image",
                "first_frame",
                "first_frame",
            ),
            typed_edge("video", "video_probe", "video", "video", "context"),
            typed_edge("video_probe", "trim", "video", "video", "source_video"),
            typed_edge("audio", "audio_probe", "audio", "audio", "context"),
            typed_edge("audio_probe", "audio_output", "audio", "audio", "context"),
        ],
    ))
    .expect("probe nodes should pass through their own data type");
}

#[test]
fn canvas_edge_contract_rejects_cross_type_probe_connections() {
    let text = node_with_kind("TextInputNode", "text", Some("inline"), None, json!({}));
    let image_probe = node_with_kind("ImageProbeNode", "image_probe", None, None, json!({}));

    let err = validate_canvas_graph_record_input(&graph_input(
        vec![text, image_probe],
        vec![typed_edge(
            "text",
            "image_probe",
            "text",
            "image",
            "context",
        )],
    ))
    .expect_err("text output must not feed image probe");

    assert!(err.to_string().contains("端口不匹配"));
}

#[test]
fn canvas_edge_contract_accepts_text_for_llm_transform() {
    let text = node_with_kind("TextInputNode", "text", Some("inline"), None, json!({}));
    let llm = node_with_kind("LlmTextNode", "llm", None, None, json!({}));
    validate_canvas_graph_record_input(&graph_input(
        vec![text, llm],
        vec![typed_edge("text", "llm", "text", "input", "context")],
    ))
    .expect("TextInputNode should feed LlmTextNode input");
}

#[test]
fn canvas_edge_contract_accepts_text_producers_for_render_text_input() {
    for source_kind in ["TextInputNode", "RenderTextNode", "LlmTextNode"] {
        let source = node_with_kind(source_kind, "source", Some("inline"), None, json!({}));
        let render = node_with_kind("RenderTextNode", "render", None, None, json!({}));

        validate_canvas_graph_record_input(&graph_input(
            vec![source, render],
            vec![typed_edge("source", "render", "text", "input", "context")],
        ))
        .unwrap_or_else(|err| {
            panic!("{source_kind}.text -> RenderTextNode.input should be accepted: {err}")
        });
    }
}

#[test]
fn canvas_edge_contract_accepts_llm_transform_chaining() {
    let first = node_with_kind("LlmTextNode", "first", None, None, json!({}));
    let second = node_with_kind("LlmTextNode", "second", None, None, json!({}));

    validate_canvas_graph_record_input(&graph_input(
        vec![first, second],
        vec![typed_edge("first", "second", "text", "input", "context")],
    ))
    .expect("LlmTextNode output should feed another LlmTextNode");
}

#[test]
fn canvas_edge_contract_uses_assembly_clip_role_for_assemble_node() {
    let video = node_with_kind(
        "VideoInputNode",
        "video",
        Some("generated_video"),
        Some(9),
        json!({}),
    );
    let assemble = node_with_kind("AssembleVideoNode", "assemble", None, None, json!({}));

    validate_canvas_graph_record_input(&graph_input(
        vec![video.clone(), assemble.clone()],
        vec![assemble_clip_edge("video", "assemble", 1)],
    ))
    .expect("VideoInputNode clip edges should use assembly_clip role");

    let err = validate_canvas_graph_record_input(&graph_input(
        vec![video, assemble],
        vec![typed_edge(
            "video",
            "assemble",
            "video",
            "clip",
            "source_video",
        )],
    ))
    .expect_err("AssembleVideoNode clip edges must not use source_video role");

    assert!(err.to_string().contains("role 无效"));
}

#[test]
fn canvas_edge_contract_accepts_generator_outputs_as_downstream_sources() {
    let prompt = node_with_kind("TextInputNode", "prompt", Some("inline"), None, json!({}));
    let generate = node_with_kind("GenerateVideoNode", "generate", None, None, json!({}));
    let assemble = node_with_kind("AssembleVideoNode", "assemble", None, None, json!({}));
    let export = node_with_kind("VideoOutputNode", "export", None, None, json!({}));

    validate_canvas_graph_record_input(&graph_input(
        vec![prompt, generate, assemble, export],
        vec![
            typed_edge("prompt", "generate", "text", "text", "context"),
            assemble_clip_edge("generate", "assemble", 1),
            typed_edge("assemble", "export", "video", "video", "final_video"),
        ],
    ))
    .expect("generated video should flow into assemble and export sink");
}

#[test]
fn canvas_edge_contract_rejects_sink_output_connections() {
    let export = node_with_kind("VideoOutputNode", "export", None, None, json!({}));
    let video = node_with_kind("GenerateVideoNode", "video", None, None, json!({}));

    let err = validate_canvas_graph_record_input(&graph_input(
        vec![export, video],
        vec![typed_edge("export", "video", "video", "text", "context")],
    ))
    .expect_err("sink nodes must not produce downstream edges");

    assert!(err.to_string().contains("端口不匹配"));
}

#[test]
fn canvas_edge_contract_requires_explicit_assembly_clip_order() {
    let video = node_with_kind(
        "VideoInputNode",
        "video",
        Some("generated_video"),
        Some(9),
        json!({}),
    );
    let assemble = node_with_kind("AssembleVideoNode", "assemble", None, None, json!({}));

    let err = validate_canvas_graph_record_input(&graph_input(
        vec![video, assemble],
        vec![typed_edge(
            "video",
            "assemble",
            "video",
            "clip",
            "assembly_clip",
        )],
    ))
    .expect_err("AssembleVideoNode clip edges must carry order_index");

    assert!(err.to_string().contains("必须设置 order_index"));
}

#[test]
fn canvas_edge_contract_rejects_duplicate_assembly_clip_order() {
    let first_video = node_with_kind(
        "VideoInputNode",
        "video-1",
        Some("generated_video"),
        Some(9),
        json!({}),
    );
    let second_video = node_with_kind(
        "VideoInputNode",
        "video-2",
        Some("generated_video"),
        Some(10),
        json!({}),
    );
    let assemble = node_with_kind("AssembleVideoNode", "assemble", None, None, json!({}));

    let err = validate_canvas_graph_record_input(&graph_input(
        vec![first_video, second_video, assemble],
        vec![
            assemble_clip_edge("video-1", "assemble", 1),
            assemble_clip_edge("video-2", "assemble", 1),
        ],
    ))
    .expect_err("AssembleVideoNode clip order_index must be unique per target");

    assert!(err.to_string().contains("片段顺序重复"));
}

#[test]
fn canvas_edge_contract_rejects_invalid_role_for_port_pair() {
    let image = node_with_kind(
        "ImageInputNode",
        "image",
        Some("generated_image"),
        Some(9),
        json!({}),
    );
    let video = node_with_kind("GenerateVideoNode", "video", None, None, json!({}));

    let err = validate_canvas_graph_record_input(&graph_input(
        vec![image, video],
        vec![typed_edge(
            "image",
            "video",
            "image",
            "first_frame",
            "context",
        )],
    ))
    .expect_err("first_frame edge must require first_frame role");

    assert!(err.to_string().contains("role 无效"));
}

#[test]
fn canvas_edge_contract_accepts_generate_video_end_frame_input() {
    let image = node_with_kind(
        "ImageInputNode",
        "image",
        Some("generated_image"),
        Some(9),
        json!({}),
    );
    let video = node_with_kind("GenerateVideoNode", "video", None, None, json!({}));

    validate_canvas_graph_record_input(&graph_input(
        vec![image, video],
        vec![typed_edge(
            "image",
            "video",
            "image",
            "end_frame",
            "end_frame",
        )],
    ))
    .expect("GenerateVideoNode end_frame should accept image input with end_frame role");
}

#[test]
fn canvas_viewport_rejects_non_object() {
    let error = validate_canvas_record_viewport_json(Some(&json!([])), "viewport")
        .expect_err("array viewport must be rejected");
    assert!(error.to_string().contains("必须是 JSON 对象"));
}

#[test]
fn canvas_graph_input_rejects_cycle() {
    let nodes = vec![
        node_with_kind("LlmTextNode", "a", Some("inline"), None, json!({})),
        node_with_kind("LlmTextNode", "b", Some("inline"), None, json!({})),
    ];
    let edges = vec![
        typed_edge("a", "b", "text", "input", "context"),
        typed_edge("b", "a", "text", "input", "context"),
    ];
    let error = validate_canvas_graph_record_input(&graph_input(nodes, edges))
        .expect_err("cyclic graph input must be rejected");
    assert!(error.to_string().contains("存在环路"));
}
