use a4n_canvas_contract::{CanvasNodeTarget, input_rules::canvas_config_i32};
use a4n_canvas_record_worker_contract::{
    CanvasArtifactResult,
    media_node::{
        ApplyCanvasMediaArtifactInput, CANVAS_IMAGE_GENERATION_COMMAND, CanvasMediaArtifactAction,
    },
};
use a4n_db::{
    DatabaseTransaction,
    canvas::{self, CanvasNodeArtifactUpdateInput},
    generation::{
        GENERATION_SPEC_TARGET_ENTITY_KIND_CANVAS_NODE,
        GENERATION_SPEC_TARGET_KIND_CANVAS_ASSEMBLY, GENERATION_SPEC_TARGET_KIND_CANVAS_IMAGE,
        GENERATION_SPEC_TARGET_KIND_CANVAS_VIDEO,
    },
};
use a4n_domain::{
    CanvasNodeRefKind,
    canvas::{CanvasNodeRecord, FreeformCanvasGenerationSpecUpsertInput},
    image::{IMAGE_TYPE_CANVAS, image_generation_step_key},
    media::{GeneratedImageRecord, GeneratedVideoRecord},
    video_workflow::{VIDEO_TYPE_CANVAS, WORKFLOW_MODE_CANVAS_VIDEO},
    workflow::{WORKFLOW_STATUS_COMPLETED, WORKFLOW_STATUS_RUNNING},
};
use a4n_worker_db_adapter::{map_database_error, map_workflow_read_error_as_conflict};
use serde_json::{Value, json};

use super::{
    CanvasRecordWorker, WorkerFailure,
    editing_artifact::publish_editing_artifact,
    registration::{
        canvas_image_record, canvas_video_record, register_canvas_image, register_canvas_video,
    },
};
use crate::{artifact_checkpoint::active_canvas_artifact_step, canvas_db_error};

impl CanvasRecordWorker {
    pub async fn apply_media_artifact(
        &self,
        user_id: i64,
        input: ApplyCanvasMediaArtifactInput,
    ) -> Result<CanvasArtifactResult, WorkerFailure> {
        let target = input.target;
        let tx = self
            .begin_canvas_artifact_write(user_id, target.project_id)
            .await?;
        let active =
            active_canvas_artifact_step(&tx, target, input.workflow_run_id, input.graph_version)
                .await?;
        let node = canvas::lock_canvas_artifact_node(
            &tx,
            target.project_id,
            target.graph_id,
            target.node_id,
            input.graph_version,
        )
        .await
        .map_err(canvas_db_error)?;
        let publishing = matches!(input.action, CanvasMediaArtifactAction::Publish { .. });
        let image_step = image_generation_step_key(CANVAS_IMAGE_GENERATION_COMMAND);
        if active.current_step_key != active.step_key
            && !(publishing
                && node.node_kind == "GenerateImageNode"
                && active.current_step_key == image_step)
        {
            return Err(WorkerFailure::conflict(
                "画布媒体产物必须由当前运行节点保存",
            ));
        }
        let spec = media_generation_spec(&input, &node, &active.input, publishing)?;
        let generation_spec_id = canvas::upsert_freeform_canvas_generation_spec_record(&tx, spec)
            .await
            .map_err(canvas_db_error)?;
        let artifacts = if let CanvasMediaArtifactAction::Publish { generated_id } = input.action {
            let (ref_kind, artifact) = match node.node_kind.as_str() {
                "GenerateImageNode" => (
                    CanvasNodeRefKind::GeneratedImage,
                    publish_image(&tx, &input, &image_step, generation_spec_id, generated_id)
                        .await?,
                ),
                "GenerateVideoNode" => (
                    CanvasNodeRefKind::GeneratedVideo,
                    publish_video(&tx, &input, generation_spec_id, generated_id).await?,
                ),
                operation => {
                    publish_editing_artifact(
                        &tx,
                        &input,
                        operation,
                        &active.input,
                        generation_spec_id,
                        generated_id,
                    )
                    .await?
                }
            };
            canvas::update_canvas_node_artifact_record(
                &tx,
                CanvasNodeArtifactUpdateInput {
                    node_id: target.node_id,
                    expected_graph_version: input.graph_version,
                    ref_type: ref_kind.to_string(),
                    ref_id: generated_id,
                    config_patch: artifact.clone(),
                },
            )
            .await
            .map_err(canvas_db_error)?;
            Some(artifact)
        } else {
            None
        };
        tx.commit().await.map_err(map_database_error)?;
        Ok(CanvasArtifactResult {
            generation_spec_id,
            artifacts,
        })
    }
}

fn media_generation_spec(
    request: &ApplyCanvasMediaArtifactInput,
    node: &CanvasNodeRecord,
    input: &Value,
    publishing: bool,
) -> Result<FreeformCanvasGenerationSpecUpsertInput, WorkerFailure> {
    if !input["source_node_ids"].is_array() {
        return Err(WorkerFailure::conflict("画布媒体节点检查点缺少来源节点"));
    }
    let mut source = json!({"source_node_ids": input["source_node_ids"]});
    let mut params = json!({"node_config": node.config_json});
    let (target_kind, workflow, fields): (_, _, &[_]) = match node.node_kind.as_str() {
        "GenerateImageNode" => (
            GENERATION_SPEC_TARGET_KIND_CANVAS_IMAGE,
            "generate_image",
            &["prompt"],
        ),
        "GenerateVideoNode" => {
            for field in ["width", "height", "duration_secs", "fps"] {
                params[field] = json!(
                    canvas_config_i32(&node.config_json, field)
                        .map_err(WorkerFailure::invalid_request)?
                );
            }
            (
                GENERATION_SPEC_TARGET_KIND_CANVAS_VIDEO,
                "generate_video",
                &[
                    "prompt",
                    "first_frame_image_id",
                    "last_frame_image_id",
                    "reference_image_ids",
                ],
            )
        }
        "ExtractFrameNode" => (
            GENERATION_SPEC_TARGET_KIND_CANVAS_IMAGE,
            "extract_frame",
            &["video_id", "frame_kind", "at_secs"],
        ),
        "TrimVideoNode" => (
            GENERATION_SPEC_TARGET_KIND_CANVAS_VIDEO,
            "trim_video",
            &["video_id", "start_secs", "end_secs"],
        ),
        "AssembleVideoNode" => (
            GENERATION_SPEC_TARGET_KIND_CANVAS_ASSEMBLY,
            "assemble",
            &["video_ids", "title"],
        ),
        _ => return Err(WorkerFailure::invalid_request("该画布节点无需发布生成媒体")),
    };
    for &field in fields {
        source[field] = input[field].clone();
    }
    if matches!(
        node.node_kind.as_str(),
        "GenerateImageNode" | "GenerateVideoNode"
    ) {
        if !source["prompt"]
            .as_str()
            .is_some_and(|value| !value.trim().is_empty())
        {
            return Err(WorkerFailure::conflict("画布媒体节点检查点缺少 prompt"));
        }
        params["config_id"] = input["config_id"].clone();
    }
    params["workflow"] = json!(workflow);
    Ok(FreeformCanvasGenerationSpecUpsertInput {
        project_id: request.target.project_id,
        target_entity_id: request.target.node_id,
        canvas_text_asset_id: input["canvas_text_asset_id"].as_i64(),
        target_kind: target_kind.into(),
        target_entity_kind: GENERATION_SPEC_TARGET_ENTITY_KIND_CANVAS_NODE.into(),
        status: if publishing {
            WORKFLOW_STATUS_COMPLETED
        } else {
            WORKFLOW_STATUS_RUNNING
        }
        .into(),
        params_json: json!({"canvas_graph_id": request.target.graph_id, "canvas_node_id": request.target.node_id,
                             "source_material": source, "params": params}),
    })
}

async fn publish_image(
    tx: &DatabaseTransaction,
    input: &ApplyCanvasMediaArtifactInput,
    image_step: &str,
    generation_spec_id: i64,
    image_id: i64,
) -> Result<Value, WorkerFailure> {
    let checkpoint = a4n_db::workflow::workflow_checkpoint_summary_by_step_in(
        tx,
        input.workflow_run_id,
        image_step,
    )
    .await
    .map_err(map_workflow_read_error_as_conflict)?;
    if !checkpoint.is_some_and(|row| {
        row.status == WORKFLOW_STATUS_COMPLETED
            && row
                .checkpoint_json
                .is_some_and(|value| value["generated_image_id"].as_i64() == Some(image_id))
    }) {
        return Err(WorkerFailure::conflict("画布图片产物缺少匹配的生成检查点"));
    }
    let image = canvas_image_record(tx, input.target.project_id, image_id).await?;
    if image.image_type != IMAGE_TYPE_CANVAS
        || !media_belongs_to_node(
            image.metadata_json.as_ref(),
            input.target,
            input.workflow_run_id,
        )
    {
        return Err(WorkerFailure::conflict("图片产物与当前画布节点运行不一致"));
    }
    image_node_artifact(tx, image, generation_spec_id, "generated_canvas_image").await
}

pub(super) async fn image_node_artifact(
    tx: &DatabaseTransaction,
    image: GeneratedImageRecord,
    generation_spec_id: i64,
    origin: &str,
) -> Result<Value, WorkerFailure> {
    let mut artifact = json!({"canvas_runtime_result": true, "data_type": "image", "generated_image_id": image.id,
                          "file_path": image.file_path, "generation_spec_id": generation_spec_id});
    let asset = register_canvas_image(tx, image, Some(generation_spec_id), origin)
        .await
        .map_err(canvas_db_error)?;
    artifact["media_asset_id"] = json!(asset.id);
    Ok(artifact)
}

async fn publish_video(
    tx: &DatabaseTransaction,
    input: &ApplyCanvasMediaArtifactInput,
    generation_spec_id: i64,
    video_id: i64,
) -> Result<Value, WorkerFailure> {
    let video = canvas_video_record(tx, input.target.project_id, video_id).await?;
    if video.video_type != VIDEO_TYPE_CANVAS
        || video.workflow_mode.as_deref() != Some(WORKFLOW_MODE_CANVAS_VIDEO)
        || !media_belongs_to_node(
            video.metadata_json.as_ref(),
            input.target,
            input.workflow_run_id,
        )
    {
        return Err(WorkerFailure::conflict(
            "视频产物与当前画布节点运行不一致或尚未完成",
        ));
    }
    let mut artifact = video_node_artifact(&video, generation_spec_id);
    artifact["status"] = json!(video.status);
    let asset = register_canvas_video(
        tx,
        video,
        Some(generation_spec_id),
        "generated_canvas_video",
    )
    .await
    .map_err(canvas_db_error)?;
    artifact["media_asset_id"] = json!(asset.id);
    Ok(artifact)
}

pub(super) fn video_node_artifact(video: &GeneratedVideoRecord, generation_spec_id: i64) -> Value {
    json!({"canvas_runtime_result": true, "data_type": "video", "generated_video_id": video.id,
           "file_path": video.file_path, "thumbnail_path": video.thumbnail_path,
           "generation_spec_id": generation_spec_id})
}

pub(super) fn media_belongs_to_node(
    metadata: Option<&Value>,
    target: CanvasNodeTarget,
    workflow_run_id: i64,
) -> bool {
    metadata
        .and_then(|value| value.get("canvas"))
        .is_some_and(|canvas| {
            canvas["graph_id"].as_i64() == Some(target.graph_id)
                && canvas["node_id"].as_i64() == Some(target.node_id)
                && canvas["workflow_run_id"].as_i64() == Some(workflow_run_id)
        })
}
