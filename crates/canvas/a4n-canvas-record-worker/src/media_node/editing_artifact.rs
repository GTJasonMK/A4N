use a4n_canvas_contract::{
    editing_node::canvas_editing_step_key, media_node::ApplyCanvasMediaArtifactInput,
};
use a4n_db::{DatabaseTransaction, canvas::sync_canvas_assembly_contract_records, workflow};
use a4n_domain::{
    CanvasNodeRefKind,
    canvas::{CanvasAssemblyContractSyncInput, CanvasAssemblySourceVideoInput},
    image::IMAGE_TYPE_CANVAS_FRAME,
    video_workflow::{
        VIDEO_TYPE_CANVAS_ASSEMBLY, VIDEO_TYPE_TRIMMED_CLIP, WORKFLOW_MODE_CANVAS_ASSEMBLY,
        WORKFLOW_MODE_CANVAS_TRIM,
    },
    workflow::WORKFLOW_STATUS_COMPLETED,
};
use a4n_worker_db_adapter::map_workflow_read_error_as_conflict;
use serde_json::{Value, json};

use super::{
    WorkerFailure,
    publication::{image_node_artifact, video_node_artifact},
    registration::{canvas_image_record, canvas_video_record, register_canvas_video},
};
use crate::canvas_db_error;

pub(super) async fn publish_editing_artifact(
    tx: &DatabaseTransaction,
    input: &ApplyCanvasMediaArtifactInput,
    node_kind: &str,
    active_input: &Value,
    spec_id: i64,
    generated_id: i64,
) -> Result<(CanvasNodeRefKind, Value), WorkerFailure> {
    let target = input.target;
    let step_key =
        canvas_editing_step_key(target.node_id).map_err(WorkerFailure::invalid_request)?;
    let completed =
        workflow::workflow_checkpoint_summary_by_step_in(tx, input.workflow_run_id, &step_key)
            .await
            .map_err(map_workflow_read_error_as_conflict)?;
    if !completed.is_some_and(|step| {
        step.status == WORKFLOW_STATUS_COMPLETED
            && step.input_fingerprint_json.as_ref() == Some(active_input)
            && step
                .checkpoint_json
                .is_some_and(|output| output["generated_id"].as_i64() == Some(generated_id))
    }) {
        return Err(WorkerFailure::conflict(
            "已渲染的画布编辑产物与本次运行不一致",
        ));
    }
    if node_kind == "ExtractFrameNode" {
        let image = canvas_image_record(tx, target.project_id, generated_id).await?;
        let matches_frame = image.metadata_json.as_ref().is_some_and(|metadata| {
            let frame = &metadata["canvas_frame"];
            frame["source_video_id"]
                .as_i64()
                .is_some_and(|id| Some(id) == active_input["video_id"].as_i64())
                && frame["frame_kind"]
                    .as_str()
                    .is_some_and(|kind| Some(kind) == active_input["frame_kind"].as_str())
        });
        if image.image_type != IMAGE_TYPE_CANVAS_FRAME || !matches_frame {
            return Err(WorkerFailure::conflict("抽帧产物与当前画布节点输入不一致"));
        }
        return Ok((
            CanvasNodeRefKind::GeneratedImage,
            image_node_artifact(tx, image, spec_id, "canvas_extracted_frame").await?,
        ));
    }
    let video = canvas_video_record(tx, target.project_id, generated_id).await?;
    let mut artifact = video_node_artifact(&video, spec_id);
    let asset_id = match node_kind {
        "TrimVideoNode" => {
            if video.video_type != VIDEO_TYPE_TRIMMED_CLIP
                || video.workflow_mode.as_deref() != Some(WORKFLOW_MODE_CANVAS_TRIM)
                || !video
                    .source_video_id
                    .is_some_and(|id| Some(id) == active_input["video_id"].as_i64())
            {
                return Err(WorkerFailure::conflict("裁剪产物与当前画布节点输入不一致"));
            }
            register_canvas_video(tx, video, Some(spec_id), "canvas_trim")
                .await
                .map_err(canvas_db_error)?
                .id
        }
        "AssembleVideoNode" => {
            if video.video_type != VIDEO_TYPE_CANVAS_ASSEMBLY
                || video.workflow_mode.as_deref() != Some(WORKFLOW_MODE_CANVAS_ASSEMBLY)
                || !video.metadata_json.as_ref().is_some_and(|metadata| {
                    metadata["canvas_assembly"]["source_video_ids"].is_array()
                        && metadata["canvas_assembly"]["source_video_ids"]
                            == active_input["video_ids"]
                })
            {
                return Err(WorkerFailure::conflict("成片产物与当前画布节点输入不一致"));
            }
            let source_ids: Vec<i64> = serde_json::from_value(active_input["video_ids"].clone())
                .map_err(|error| {
                    WorkerFailure::invalid_request(format!("画布成片来源无效: {error}"))
                })?;
            sync_canvas_assembly_contract_records(
                tx,
                CanvasAssemblyContractSyncInput {
                    project_id: target.project_id,
                    graph_id: target.graph_id,
                    node_id: target.node_id,
                    assembly_video_id: video.id,
                    generation_spec_id: Some(spec_id),
                    source_videos: source_ids
                        .into_iter()
                        .map(|video_id| CanvasAssemblySourceVideoInput { video_id })
                        .collect(),
                },
            )
            .await
            .map_err(canvas_db_error)?
            .preview_media_asset_id
        }
        other => {
            return Err(WorkerFailure::invalid_request(format!(
                "不支持的 Canvas 编辑节点类型: {other}"
            )));
        }
    };
    artifact["media_asset_id"] = json!(asset_id);
    Ok((CanvasNodeRefKind::GeneratedVideo, artifact))
}
