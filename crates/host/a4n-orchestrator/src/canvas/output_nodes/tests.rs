use std::sync::Arc;

use a4n_canvas_contract::CanvasNodeTarget;
use a4n_db::{
    DatabaseConnection,
    canvas::{CanvasEdgeRecordInput, CanvasGraphRecordInput, CanvasNodeRecordInput},
    project::{CreateCanvasProjectParams, create_canvas_project_record},
};
use a4n_db_models::models::{
    ai::{generated_image, generated_video},
    canvas::{canvas_node, canvas_text_asset},
    generation::{workflow_checkpoint, workflow_run},
    media::media_asset,
};
use a4n_domain::image::IMAGE_TYPE_CANVAS;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::{Value, json};

use crate::{OrchestratorContext, test_support::TestOrchestratorBuilder};

use crate::canvas::test_support::run_result_node;

#[tokio::test]
async fn canvas_output_application_persists_text_image_audio_and_video_artifacts() {
    let (database, context) = setup_context().await;
    let project = create_canvas_project_record(
        database.as_ref(),
        1,
        CreateCanvasProjectParams {
            title: "Canvas Output application 测试".to_string(),
            description: String::new(),
        },
    )
    .await
    .expect("测试项目应创建成功");
    let image = insert_generated_image(database.as_ref(), project.id).await;
    let video = insert_generated_video(database.as_ref(), project.id).await;
    let audio = insert_audio_asset(database.as_ref(), project.id).await;
    let document = context
        .save_canvas_graph_record(
            project.id,
            CanvasGraphRecordInput {
                id: None,
                expected_version: None,
                name: Some("输出节点测试画布".to_string()),
                graph_kind: Some("video_studio".to_string()),
                viewport_json: None,
                nodes: vec![
                    record_node(
                        "text-source",
                        "TextInputNode",
                        json!({"content": "最终字幕"}),
                    ),
                    record_node(
                        "text-output",
                        "TextOutputNode",
                        json!({"title": "字幕输出"}),
                    ),
                    referenced_record_node(
                        "image-source",
                        "ImageInputNode",
                        "generated_image",
                        image.id,
                    ),
                    record_node("image-output", "ImageOutputNode", json!({})),
                    referenced_record_node(
                        "audio-source",
                        "AudioInputNode",
                        "media_asset",
                        audio.id,
                    ),
                    record_node("audio-output", "AudioOutputNode", json!({})),
                    referenced_record_node(
                        "video-source",
                        "VideoInputNode",
                        "generated_video",
                        video.id,
                    ),
                    record_node("video-output", "VideoOutputNode", json!({})),
                ],
                edges: vec![
                    record_edge("text-source", "text-output", "text", "text"),
                    record_edge("image-source", "image-output", "image", "image"),
                    record_edge("audio-source", "audio-output", "audio", "audio"),
                    record_edge_with_role(
                        "video-source",
                        "video-output",
                        "video",
                        "video",
                        "final_video",
                    ),
                ],
            },
            chrono::Utc::now().naive_utc(),
        )
        .await
        .expect("测试画布应保存成功");

    let expected_refs = [
        ("TextOutputNode", "canvas_text_asset"),
        ("ImageOutputNode", "generated_image"),
        ("AudioOutputNode", "media_asset"),
        ("VideoOutputNode", "generated_video"),
    ];
    for (node_kind, expected_ref_type) in expected_refs {
        let node = document
            .nodes
            .iter()
            .find(|node| node.node_kind == node_kind)
            .expect("输出节点应存在");
        let summary = run_result_node(
            &context,
            &database,
            CanvasNodeTarget {
                project_id: project.id,
                graph_id: document.graph.id,
                node_id: node.id,
            },
            document.graph.version,
            &node.node_kind,
            None,
        )
        .await
        .expect("输出节点 application 应成功");
        let persisted_node = canvas_node::Entity::find_by_id(node.id)
            .one(database.as_ref())
            .await
            .expect("应可查询输出节点")
            .expect("输出节点应存在");
        let run = workflow_run::Entity::find_by_id(summary.workflow_run_id)
            .one(database.as_ref())
            .await
            .expect("应可查询输出 workflow")
            .expect("输出 workflow 应存在");
        let checkpoint = workflow_checkpoint::Entity::find()
            .filter(workflow_checkpoint::Column::WorkflowRunId.eq(summary.workflow_run_id))
            .filter(workflow_checkpoint::Column::StepKey.eq(format!("canvas_node:{}", node.id)))
            .one(database.as_ref())
            .await
            .expect("应可查询输出 checkpoint")
            .expect("输出 checkpoint 应存在");

        assert_eq!(
            summary.status, "completed",
            "{node_kind} 输出失败: {:?}",
            summary.error_message
        );
        assert_eq!(run.status, "completed");
        assert_eq!(persisted_node.ref_type.as_deref(), Some(expected_ref_type));
        assert_eq!(persisted_node.state, "completed");
        assert!(persisted_node.ref_id.is_some());
        assert_eq!(checkpoint.status, "completed");
    }

    let text_assets = canvas_text_asset::Entity::find()
        .all(database.as_ref())
        .await
        .expect("应可查询文本输出资产");
    assert!(text_assets.iter().any(|asset| {
        asset.project_id == project.id && asset.title == "字幕输出" && asset.content == "最终字幕"
    }));
}

#[tokio::test]
async fn canvas_output_application_marks_workflow_failed_when_artifact_is_missing() {
    let (database, context) = setup_context().await;
    let project = create_canvas_project_record(
        database.as_ref(),
        1,
        CreateCanvasProjectParams {
            title: "Canvas Output failure 测试".to_string(),
            description: String::new(),
        },
    )
    .await
    .expect("测试项目应创建成功");
    let document = context
        .save_canvas_graph_record(
            project.id,
            CanvasGraphRecordInput {
                id: None,
                expected_version: None,
                name: Some("输出失败测试画布".to_string()),
                graph_kind: Some("video_studio".to_string()),
                viewport_json: None,
                nodes: vec![
                    record_node("image-source", "GenerateImageNode", json!({})),
                    record_node("image-output", "ImageOutputNode", json!({})),
                ],
                edges: vec![record_edge(
                    "image-source",
                    "image-output",
                    "image",
                    "image",
                )],
            },
            chrono::Utc::now().naive_utc(),
        )
        .await
        .expect("测试画布应保存成功");
    let source = document
        .nodes
        .iter()
        .find(|node| node.node_kind == "GenerateImageNode")
        .expect("图片源节点应存在");
    let node = document
        .nodes
        .iter()
        .find(|node| node.node_kind == "ImageOutputNode")
        .expect("图片输出节点应存在");

    let summary = run_result_node(
        &context,
        &database,
        CanvasNodeTarget {
            project_id: project.id,
            graph_id: document.graph.id,
            node_id: node.id,
        },
        document.graph.version,
        &node.node_kind,
        Some(source.id),
    )
    .await
    .expect("产物缺失应返回持久化后的 failed summary");
    let run = workflow_run::Entity::find_by_id(summary.workflow_run_id)
        .one(database.as_ref())
        .await
        .expect("应可查询失败 workflow")
        .expect("失败 workflow 应存在");

    assert_eq!(summary.status, "failed");
    assert!(
        summary
            .error_message
            .as_deref()
            .is_some_and(|message| message.contains("图片输出不存在"))
    );
    assert_eq!(run.status, "failed");
}

async fn setup_context() -> (Arc<DatabaseConnection>, OrchestratorContext) {
    let database = Arc::new(a4n_migration::test_support::connect_test_database().await);
    a4n_db::package::ensure_host_package_states(database.as_ref(), &["canvas".into()])
        .await
        .unwrap();
    crate::test_support::create_test_user(database.as_ref()).await;
    let context = TestOrchestratorBuilder::new(Arc::clone(&database))
        .build()
        .await;
    (database, context)
}

async fn insert_generated_image(
    database: &DatabaseConnection,
    project_id: i64,
) -> generated_image::Model {
    generated_image::ActiveModel {
        project_id: Set(project_id),
        image_type: Set(IMAGE_TYPE_CANVAS.to_string()),
        file_path: Set("projects/output/image.png".to_string()),
        prompt: Set("测试图片".to_string()),
        model: Set("test-model".to_string()),
        width: Set(1024),
        height: Set(576),
        file_size: Set(Some(4)),
        ai_score: Set(None),
        is_favorite: Set(false),
        chapter_id: Set(None),
        panel_id: Set(None),
        metadata_json: Set(None),
        created_at: Set(chrono::Utc::now().naive_utc()),
        ..Default::default()
    }
    .insert(database)
    .await
    .expect("生成图片应创建成功")
}

async fn insert_generated_video(
    database: &DatabaseConnection,
    project_id: i64,
) -> generated_video::Model {
    let now = chrono::Utc::now().naive_utc();
    generated_video::ActiveModel {
        project_id: Set(project_id),
        chapter_id: Set(None),
        video_type: Set(a4n_domain::video_workflow::VIDEO_TYPE_CANVAS.to_string()),
        workflow_mode: Set(None),
        file_path: Set(Some("projects/output/video.mp4".to_string())),
        thumbnail_path: Set(Some("projects/output/video.jpg".to_string())),
        prompt: Set("测试视频".to_string()),
        negative_prompt: Set(None),
        model: Set("test-model".to_string()),
        width: Set(1024),
        height: Set(576),
        duration_secs: Set(3.0),
        fps: Set(24),
        file_size: Set(Some(8)),
        source_video_id: Set(None),
        source_image_id: Set(None),
        status: Set("completed".to_string()),
        provider_job_id: Set(None),
        error_message: Set(None),
        metadata_json: Set(None),
        is_favorite: Set(false),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(database)
    .await
    .expect("生成视频应创建成功")
}

async fn insert_audio_asset(database: &DatabaseConnection, project_id: i64) -> media_asset::Model {
    let now = chrono::Utc::now().naive_utc();
    media_asset::ActiveModel {
        project_id: Set(project_id),
        root_project_id: Set(project_id),
        source_snapshot_id: Set(None),
        source_chapter_id: Set(None),
        source_snapshot_chapter_id: Set(None),
        media_kind: Set("audio".to_string()),
        origin: Set("canvas_input".to_string()),
        file_path: Set(Some("projects/output/audio.wav".to_string())),
        thumbnail_path: Set(None),
        width: Set(None),
        height: Set(None),
        duration_secs: Set(Some(2.5)),
        fps: Set(None),
        file_size: Set(Some(16)),
        checksum: Set(None),
        status: Set("completed".to_string()),
        error_message: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(database)
    .await
    .expect("音频媒体资产应创建成功")
}

fn record_node(client_id: &str, node_kind: &str, config_json: Value) -> CanvasNodeRecordInput {
    CanvasNodeRecordInput {
        client_id: client_id.to_string(),
        node_kind: node_kind.to_string(),
        ref_type: None,
        ref_id: None,
        config_json: Some(config_json),
        position_json: json!({"x": 0, "y": 0}),
        state: None,
    }
}

fn referenced_record_node(
    client_id: &str,
    node_kind: &str,
    ref_type: &str,
    ref_id: i64,
) -> CanvasNodeRecordInput {
    CanvasNodeRecordInput {
        ref_type: Some(ref_type.to_string()),
        ref_id: Some(ref_id),
        ..record_node(client_id, node_kind, json!({}))
    }
}

fn record_edge(
    source_client_id: &str,
    target_client_id: &str,
    source_port: &str,
    target_port: &str,
) -> CanvasEdgeRecordInput {
    record_edge_with_role(
        source_client_id,
        target_client_id,
        source_port,
        target_port,
        "context",
    )
}

fn record_edge_with_role(
    source_client_id: &str,
    target_client_id: &str,
    source_port: &str,
    target_port: &str,
    role: &str,
) -> CanvasEdgeRecordInput {
    CanvasEdgeRecordInput {
        source_client_id: source_client_id.to_string(),
        target_client_id: target_client_id.to_string(),
        source_port: source_port.to_string(),
        target_port: target_port.to_string(),
        role: role.to_string(),
        config_json: None,
    }
}
