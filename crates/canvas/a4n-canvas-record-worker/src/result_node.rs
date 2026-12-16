use a4n_canvas_contract::{
    CanvasNodeTarget,
    input_rules::canvas_config_string,
    result_node::{ApplyCanvasResultNodeInput, CanvasResultNodeValue, PreparedCanvasResultNode},
};
use a4n_db::{
    DatabaseTransaction,
    canvas::{self, CanvasNodeArtifactUpdateInput, CanvasNodeObservationUpdateInput},
    video::read_models::{generated_image_by_id, generated_video_by_id},
    workflow::WorkflowCheckpointSummary,
};
use a4n_domain::{
    CanvasNodeRefKind,
    canvas::{
        CanvasGraphRecordDocument, CanvasNodeRecord, CanvasTextAssetRecordInput,
        source_canvas_text_asset_id,
    },
};
use a4n_worker_db_adapter::map_database_error;
use chrono::Utc;
use serde_json::{Value, json};

use crate::{
    CanvasRecordWorker, WorkerFailure, artifact_checkpoint::active_canvas_artifact_step,
    canvas_db_error,
};

mod input;
#[cfg(test)]
mod tests;

use input::{CanvasOutputDataType, collect_canvas_output_value, validate_canvas_output_value};

pub(super) fn prepare_result_node(
    node: &CanvasNodeRecord,
    document: &CanvasGraphRecordDocument,
    checkpoints: Option<&[WorkflowCheckpointSummary]>,
) -> Result<PreparedCanvasResultNode, WorkerFailure> {
    let data_type = CanvasOutputDataType::from_node_kind(&node.node_kind)
        .map_err(WorkerFailure::invalid_request)?;
    let probe = node.node_kind.ends_with("ProbeNode");
    let video_output = !probe && data_type == CanvasOutputDataType::Video;
    let value = collect_canvas_output_value(
        node,
        document,
        checkpoints,
        data_type,
        &node.node_kind,
        video_output,
    )
    .map_err(WorkerFailure::invalid_request)?;
    validate_result_node_value(&value, data_type, &node.node_kind, probe)?;
    let target = CanvasNodeTarget {
        project_id: document.graph.project_id,
        graph_id: document.graph.id,
        node_id: node.id,
    };
    Ok(PreparedCanvasResultNode {
        input_fingerprint_json: result_node_fingerprint(
            target,
            document.graph.version,
            data_type,
            probe,
            &value,
        ),
        value,
    })
}

fn validate_result_node_value(
    value: &CanvasResultNodeValue,
    data_type: CanvasOutputDataType,
    node_kind: &str,
    probe: bool,
) -> Result<(), WorkerFailure> {
    if !probe && data_type == CanvasOutputDataType::Video && value.generated_video_id.is_none() {
        return Err(WorkerFailure::invalid_request(
            "VideoOutputNode 缺少可输出的视频输入",
        ));
    }
    validate_canvas_output_value(value, data_type, node_kind)
        .map_err(WorkerFailure::invalid_request)
}

fn result_node_fingerprint(
    target: CanvasNodeTarget,
    graph_version: i32,
    data_type: CanvasOutputDataType,
    probe: bool,
    value: &CanvasResultNodeValue,
) -> Value {
    let mut fingerprint = json!({
        "project_id": target.project_id, "graph_id": target.graph_id, "node_id": target.node_id,
        "graph_version": graph_version, "data_type": data_type.as_str(),
        "source_node_ids": value.source_node_ids,
    });
    if !probe {
        fingerprint["generated_image_id"] = json!(value.generated_image_id);
        fingerprint["generated_video_id"] = json!(value.generated_video_id);
        fingerprint["media_asset_id"] = json!(value.media_asset_id);
    }
    fingerprint
}

impl CanvasRecordWorker {
    pub async fn apply_result_node(
        &self,
        user_id: i64,
        input: ApplyCanvasResultNodeInput,
    ) -> Result<Value, WorkerFailure> {
        let target = input.target;
        let tx = self
            .begin_canvas_artifact_write(user_id, target.project_id)
            .await?;
        let active =
            active_canvas_artifact_step(&tx, target, input.workflow_run_id, input.graph_version)
                .await?;
        if active.current_step_key != active.step_key {
            return Err(WorkerFailure::conflict("画布结果必须由当前运行节点保存"));
        }
        let node = canvas::lock_canvas_artifact_node(
            &tx,
            target.project_id,
            target.graph_id,
            target.node_id,
            input.graph_version,
        )
        .await
        .map_err(canvas_db_error)?;
        let data_type = CanvasOutputDataType::from_node_kind(&node.node_kind)
            .map_err(WorkerFailure::invalid_request)?;
        let probe = node.node_kind.ends_with("ProbeNode");
        let value = &input.value;
        validate_result_node_value(value, data_type, &node.node_kind, probe)?;
        if active.input
            != result_node_fingerprint(target, input.graph_version, data_type, probe, value)
        {
            return Err(WorkerFailure::conflict("画布结果与运行检查点的输入不一致"));
        }
        let (mut artifacts, reference) =
            project_result(&tx, target.project_id, &node, data_type, probe, value).await?;
        if probe {
            artifacts["source_node_ids"] = json!(value.source_node_ids);
            canvas::update_canvas_node_observation_record(
                &tx,
                CanvasNodeObservationUpdateInput {
                    node_id: target.node_id,
                    expected_graph_version: input.graph_version,
                    config_patch: canvas_probe_observation_patch(
                        &artifacts,
                        &value.source_node_ids,
                    ),
                },
            )
            .await
            .map_err(canvas_db_error)?;
        } else {
            let (ref_type, ref_id) =
                reference.ok_or_else(|| WorkerFailure::internal("画布输出缺少产物引用"))?;
            canvas::update_canvas_node_artifact_record(
                &tx,
                CanvasNodeArtifactUpdateInput {
                    node_id: target.node_id,
                    expected_graph_version: input.graph_version,
                    ref_type: ref_type.to_string(),
                    ref_id,
                    config_patch: artifacts.clone(),
                },
            )
            .await
            .map_err(canvas_db_error)?;
        }
        tx.commit().await.map_err(map_database_error)?;
        Ok(artifacts)
    }
}

async fn project_result(
    tx: &DatabaseTransaction,
    project_id: i64,
    node: &CanvasNodeRecord,
    data_type: CanvasOutputDataType,
    probe: bool,
    value: &CanvasResultNodeValue,
) -> Result<(Value, Option<(CanvasNodeRefKind, i64)>), WorkerFailure> {
    let kind = data_type.as_str();
    match (
        data_type,
        value.generated_image_id,
        value.generated_video_id,
    ) {
        (CanvasOutputDataType::Text, _, _) => {
            let text = value.text.as_deref().map(str::trim).ok_or_else(|| {
                WorkerFailure::invalid_request(format!("{} 缺少文本输入", node.node_kind))
            })?;
            if probe {
                return Ok((json!({"data_type": kind, "text": text}), None));
            }
            let asset = canvas::upsert_canvas_text_asset_record(
                tx,
                project_id,
                CanvasTextAssetRecordInput {
                    id: source_canvas_text_asset_id(node)
                        .map_err(WorkerFailure::invalid_request)?,
                    expected_version: None,
                    title: canvas_config_string(&node.config_json, "title")
                        .unwrap_or_else(|| "文本输出".into()),
                    text_kind: "canvas_output".into(),
                    content: text.to_string(),
                },
                Utc::now().naive_utc(),
            )
            .await
            .map_err(canvas_db_error)?;
            return Ok((
                json!({
                    "data_type": kind, "canvas_text_asset_id": asset.id, "title": asset.title, "text": asset.content,
                }),
                Some((CanvasNodeRefKind::CanvasTextAsset, asset.id)),
            ));
        }
        (CanvasOutputDataType::Image, Some(image_id), _) => {
            let image = generated_image_by_id(tx, image_id)
                .await
                .map_err(map_database_error)?
                .filter(|image| image.project_id == project_id)
                .ok_or_else(|| {
                    let label = if probe {
                        "图片探针引用的图片不存在"
                    } else {
                        "图片输出不存在"
                    };
                    WorkerFailure::invalid_request(format!("{label}: {image_id}"))
                })?;
            return Ok((
                json!({
                    "data_type": kind, "generated_image_id": image.id,
                    "file_path": image.file_path, "media_asset_id": value.media_asset_id,
                }),
                Some((CanvasNodeRefKind::GeneratedImage, image.id)),
            ));
        }
        (CanvasOutputDataType::Video, _, Some(video_id)) => {
            let video = generated_video_by_id(tx, video_id)
                .await
                .map_err(map_database_error)?
                .filter(|video| video.project_id == project_id)
                .ok_or_else(|| {
                    let label = if probe {
                        "视频探针引用的视频不存在"
                    } else {
                        "画布输出视频不存在"
                    };
                    WorkerFailure::invalid_request(format!("{label}: {video_id}"))
                })?;
            let mut artifact = json!({
                "data_type": kind, "generated_video_id": video.id,
                "file_path": video.file_path, "thumbnail_path": video.thumbnail_path,
            });
            if probe {
                artifact["media_asset_id"] = json!(value.media_asset_id);
            } else {
                artifact["output"] = json!({
                    "kind": kind, "generated_video_id": video.id,
                    "file_path": video.file_path, "thumbnail_path": video.thumbnail_path,
                });
            }
            return Ok((
                artifact,
                Some((CanvasNodeRefKind::GeneratedVideo, video.id)),
            ));
        }
        _ => {}
    }
    let asset_id = value.media_asset_id.ok_or_else(|| {
        WorkerFailure::invalid_request(format!("{} 缺少媒体输入", node.node_kind))
    })?;
    let asset = canvas::canvas_media_asset_by_id(tx, project_id, asset_id, kind)
        .await
        .map_err(canvas_db_error)?
        .ok_or_else(|| {
            WorkerFailure::invalid_request(format!(
                "{} 的媒体资产不存在: {asset_id}",
                node.node_kind
            ))
        })?;
    let mut artifact =
        json!({"data_type": kind, "media_asset_id": asset_id, "file_path": asset.file_path});
    if data_type != CanvasOutputDataType::Audio {
        artifact["thumbnail_path"] = json!(asset.thumbnail_path);
    }
    if data_type != CanvasOutputDataType::Image {
        artifact["duration_secs"] = json!(asset.duration_secs);
    }
    Ok((artifact, Some((CanvasNodeRefKind::MediaAsset, asset_id))))
}

fn canvas_probe_observation_patch(artifact: &Value, source_node_ids: &[i64]) -> Value {
    json!({
        "canvas_runtime_result": true,
        "observed_data_type": artifact.get("data_type").and_then(Value::as_str),
        "observed_text": artifact.get("text").and_then(Value::as_str),
        "generated_image_id": artifact.get("generated_image_id").and_then(Value::as_i64),
        "generated_video_id": artifact.get("generated_video_id").and_then(Value::as_i64),
        "media_asset_id": artifact.get("media_asset_id").and_then(Value::as_i64),
        "file_path": artifact.get("file_path").and_then(Value::as_str),
        "thumbnail_path": artifact.get("thumbnail_path").and_then(Value::as_str),
        "duration_secs": artifact.get("duration_secs").and_then(Value::as_f64),
        "source_node_ids": source_node_ids,
    })
}
