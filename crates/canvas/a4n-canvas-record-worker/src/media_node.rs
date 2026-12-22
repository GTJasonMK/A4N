use a4n_canvas_contract::{
    input_rules::{
        canvas_config_i32, canvas_config_i64, canvas_config_string,
        ensure_canvas_provider_slot_ready, incoming_edges, source_node,
    },
    source_checkpoint::source_node_output_id,
    source_text::{
        collect_canvas_text_source_context, first_canvas_text_asset_id, source_text_value,
    },
};
use a4n_canvas_record_worker_contract::media_node::{
    CanvasImageNodeInput, CanvasNodePreparation, CanvasVideoNodeInput, PrepareCanvasNodeInput,
    PreparedCanvasNode, PreparedCanvasNodeInput,
};
use a4n_db::workflow::WorkflowCheckpointSummary;
use a4n_domain::{
    CanvasNodeRefKind,
    canvas::{CanvasGraphRecordDocument, CanvasNodeRecord, canvas_node_step_key},
};
use a4n_worker_db_adapter::map_database_error;
use serde_json::Value;

use super::{CanvasRecordWorker, ProjectAccessRole, WorkerFailure};

mod audio_import;
mod editing_artifact;
mod editing_input;
mod editing_records;
mod publication;
mod registration;
mod video_file;
mod video_generation;

pub(super) use editing_records::routes as editing_record_routes;

#[cfg(test)]
mod tests;

impl CanvasRecordWorker {
    pub async fn prepare_node(
        &self,
        user_id: i64,
        input: PrepareCanvasNodeInput,
    ) -> Result<PreparedCanvasNode, WorkerFailure> {
        let preview = input.preparation == CanvasNodePreparation::Preview;
        if preview && input.workflow_run_id.is_some() {
            return Err(WorkerFailure::invalid_request(
                "画布请求预览不能绑定运行中的工作流",
            ));
        }
        let role = if preview {
            ProjectAccessRole::Viewer
        } else {
            ProjectAccessRole::Editor
        };
        self.state
            .verify_project_permission(input.target.project_id, user_id, role)
            .await?;
        let (document, checkpoints) = self
            .node_execution_document(
                input.target,
                input.expected_graph_version,
                input.workflow_run_id,
            )
            .await?;
        let node = document
            .nodes
            .iter()
            .find(|node| node.id == input.target.node_id)
            .ok_or_else(|| {
                WorkerFailure::not_found(format!("画布节点不存在: {}", input.target.node_id))
            })?;
        let prepared = match (input.preparation, node.node_kind.as_str()) {
            (
                CanvasNodePreparation::Preview | CanvasNodePreparation::GenerateImage,
                "GenerateImageNode",
            ) => PreparedCanvasNodeInput::Image(
                build_canvas_image_node_input(node, &document, checkpoints.as_deref())
                    .map_err(WorkerFailure::invalid_request)?,
            ),
            (
                CanvasNodePreparation::Preview | CanvasNodePreparation::GenerateVideo,
                "GenerateVideoNode",
            ) => {
                let step_key =
                    canvas_node_step_key(node.id).map_err(WorkerFailure::invalid_request)?;
                let node_input =
                    build_canvas_video_node_input(node, &document, checkpoints.as_deref())
                        .map_err(WorkerFailure::invalid_request)?;
                let resume_video = if let Some(workflow_run_id) = input.workflow_run_id
                    && checkpoints.as_ref().is_some_and(|items| {
                        items
                            .iter()
                            .any(|checkpoint| checkpoint.step_key == step_key)
                    }) {
                    let mut videos = a4n_db::video::read_models::canvas_video_records_for_resume(
                        self.state.database.executor(),
                        input.target.project_id,
                        input.target.graph_id,
                        input.target.node_id,
                        workflow_run_id,
                    )
                    .await
                    .map_err(map_database_error)?;
                    if videos.len() > 1 {
                        return Err(WorkerFailure::conflict(format!(
                            "画布工作流 #{workflow_run_id} 的节点 #{} 有多个历史视频提交，无法确认原任务",
                            node.id
                        )));
                    }
                    videos.pop().map(Box::new)
                } else {
                    None
                };
                PreparedCanvasNodeInput::Video {
                    input: node_input,
                    resume_video,
                }
            }
            (CanvasNodePreparation::Preview, "LlmTextNode") => PreparedCanvasNodeInput::LlmText,
            (CanvasNodePreparation::Edit, _) => PreparedCanvasNodeInput::Editing(
                editing_input::build_canvas_editing_node_input(
                    node,
                    &document,
                    checkpoints.as_deref(),
                )
                .map_err(WorkerFailure::invalid_request)?,
            ),
            (CanvasNodePreparation::ResolveResult, _) => PreparedCanvasNodeInput::Result(
                crate::result_node::prepare_result_node(node, &document, checkpoints.as_deref())?,
            ),
            (CanvasNodePreparation::Preview, other) => {
                return Err(WorkerFailure::invalid_request(format!(
                    "画布节点不支持模型请求预览: {other}"
                )));
            }
            (_, other) => {
                return Err(WorkerFailure::invalid_request(format!(
                    "画布媒体执行入口与节点类型不一致: {other}"
                )));
            }
        };
        Ok(PreparedCanvasNode {
            graph_version: document.graph.version,
            input: prepared,
        })
    }
}

fn build_canvas_image_node_input(
    node: &CanvasNodeRecord,
    document: &CanvasGraphRecordDocument,
    checkpoints: Option<&[WorkflowCheckpointSummary]>,
) -> Result<CanvasImageNodeInput, String> {
    ensure_canvas_provider_slot_ready(&node.config_json, "图片")?;
    let sources =
        collect_canvas_text_source_context(node, document, checkpoints, "GenerateImageNode")?;
    if sources.text.trim().is_empty() {
        return Err("GenerateImageNode 缺少 prompt 输入".to_string());
    }
    let width = canvas_config_i32(&node.config_json, "width")?
        .ok_or_else(|| "GenerateImageNode 必须设置正整数 width".to_string())?;
    let height = canvas_config_i32(&node.config_json, "height")?
        .ok_or_else(|| "GenerateImageNode 必须设置正整数 height".to_string())?;
    Ok(CanvasImageNodeInput {
        prompt: sources.text,
        config_id: canvas_config_i64(&node.config_json, "image_config_id")?,
        width,
        height,
        canvas_text_asset_id: sources.canvas_text_asset_id,
        source_node_ids: sources.source_node_ids,
    })
}

fn build_canvas_video_node_input(
    node: &CanvasNodeRecord,
    document: &CanvasGraphRecordDocument,
    checkpoints: Option<&[WorkflowCheckpointSummary]>,
) -> Result<CanvasVideoNodeInput, String> {
    let mut prompt_parts = Vec::new();
    let mut first_frame_image_id = None;
    let mut last_frame_image_id = None;
    let mut reference_image_ids = Vec::new();
    let mut source_node_ids = Vec::new();
    for edge in incoming_edges(document, node.id) {
        let source = source_node(document, edge.source_node_id)?;
        source_node_ids.push(source.id);
        if let Some(prompt) = source_text_value(source, document, checkpoints, "GenerateVideoNode")?
        {
            prompt_parts.push(prompt);
        }
        if let Some(image_id) = source_node_output_id(
            checkpoints,
            source,
            "GenerateVideoNode",
            "generated_image_id",
            CanvasNodeRefKind::GeneratedImage,
        )? {
            match edge.target_port.as_str() {
                "first_frame" => set_single_image_input(
                    &mut first_frame_image_id,
                    image_id,
                    "GenerateVideoNode 首帧输入",
                )?,
                "end_frame" => set_single_image_input(
                    &mut last_frame_image_id,
                    image_id,
                    "GenerateVideoNode 尾帧输入",
                )?,
                "reference_image" if !reference_image_ids.contains(&image_id) => {
                    reference_image_ids.push(image_id);
                }
                "text" => {}
                other => {
                    return Err(format!(
                        "GenerateVideoNode 图片输入端口无效: target_port={other}, role={}",
                        edge.role
                    ));
                }
            }
        }
    }
    let input_mode = generate_video_input_mode(node.config_json.get("input_mode"))?;
    validate_generate_video_image_inputs(
        input_mode,
        first_frame_image_id,
        last_frame_image_id,
        &reference_image_ids,
    )?;
    let prompt = prompt_parts
        .into_iter()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    ensure_canvas_provider_slot_ready(&node.config_json, "视频")?;
    if prompt.trim().is_empty() {
        return Err("GenerateVideoNode 缺少 prompt 输入".to_string());
    }
    Ok(CanvasVideoNodeInput {
        prompt,
        negative_prompt: canvas_config_string(&node.config_json, "negative_prompt"),
        config_id: canvas_config_i64(&node.config_json, "video_config_id")?,
        width: canvas_config_i32(&node.config_json, "width")?,
        height: canvas_config_i32(&node.config_json, "height")?,
        duration_secs: canvas_config_i32(&node.config_json, "duration_secs")?,
        fps: canvas_config_i32(&node.config_json, "fps")?,
        first_frame_image_id,
        last_frame_image_id,
        reference_image_ids,
        source_node_ids,
        canvas_text_asset_id: first_canvas_text_asset_id(node, document)?,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GenerateVideoInputMode {
    TextOnly,
    FirstFrame,
    FirstEndFrame,
    ReferenceImages,
}

fn generate_video_input_mode(value: Option<&Value>) -> Result<GenerateVideoInputMode, String> {
    let value = value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "GenerateVideoNode 缺少 input_mode".to_string())?;
    match value {
        "text_only" => Ok(GenerateVideoInputMode::TextOnly),
        "first_frame" => Ok(GenerateVideoInputMode::FirstFrame),
        "first_end_frame" => Ok(GenerateVideoInputMode::FirstEndFrame),
        "reference_images" => Ok(GenerateVideoInputMode::ReferenceImages),
        other => Err(format!("GenerateVideoNode input_mode 无效: {other}")),
    }
}

fn validate_generate_video_image_inputs(
    mode: GenerateVideoInputMode,
    first_frame_image_id: Option<i64>,
    last_frame_image_id: Option<i64>,
    reference_image_ids: &[i64],
) -> Result<(), String> {
    match mode {
        GenerateVideoInputMode::TextOnly => {
            if first_frame_image_id.is_some()
                || last_frame_image_id.is_some()
                || !reference_image_ids.is_empty()
            {
                return Err("GenerateVideoNode 当前为仅提示词模式，不能连接图片输入".to_string());
            }
        }
        GenerateVideoInputMode::FirstFrame => {
            if first_frame_image_id.is_none() {
                return Err("GenerateVideoNode 首帧模式缺少 first_frame 输入".to_string());
            }
            if last_frame_image_id.is_some() || !reference_image_ids.is_empty() {
                return Err("GenerateVideoNode 首帧模式只能连接 first_frame 输入".to_string());
            }
        }
        GenerateVideoInputMode::FirstEndFrame => {
            if first_frame_image_id.is_none() || last_frame_image_id.is_none() {
                return Err(
                    "GenerateVideoNode 首尾帧模式必须同时连接 first_frame 和 end_frame 输入"
                        .to_string(),
                );
            }
            if !reference_image_ids.is_empty() {
                return Err("GenerateVideoNode 首尾帧模式不能连接 reference_image 输入".to_string());
            }
        }
        GenerateVideoInputMode::ReferenceImages => {
            if reference_image_ids.is_empty() {
                return Err("GenerateVideoNode 参考图模式缺少 reference_image 输入".to_string());
            }
            if first_frame_image_id.is_some() || last_frame_image_id.is_some() {
                return Err("GenerateVideoNode 参考图模式只能连接 reference_image 输入".to_string());
            }
        }
    }
    Ok(())
}

fn set_single_image_input(
    slot: &mut Option<i64>,
    image_id: i64,
    label: &str,
) -> Result<(), String> {
    if let Some(existing) = *slot
        && existing != image_id
    {
        return Err(format!("{label}只允许一个来源"));
    }
    *slot = Some(image_id);
    Ok(())
}
