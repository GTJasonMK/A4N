use a4n_api_contract::canvas::CanvasRunSummary;
use a4n_canvas_contract::{
    CanvasAssembleVideosHostInput, CanvasEditingNodeApplicationInput,
    CanvasEditingNodeApplicationPort, CanvasEditingNodeHostPort, CanvasExtractFrameHostInput,
    CanvasNodeTarget, CanvasNodeWorkerPort, CanvasTrimVideoHostInput,
    editing_node::{CanvasEditingNodeInput, canvas_editing_step_key},
    media_node::{
        CanvasMediaArtifactAction, CanvasNodePreparation, PrepareCanvasNodeInput,
        PreparedCanvasNodeInput,
    },
};
use a4n_error::AppError;
use serde_json::json;

use crate::{
    OrchestratorContext, canvas::CanvasNodeRunHandle, workflow::CompletedWorkflowCheckpointInput,
};

#[async_trait::async_trait]
impl CanvasEditingNodeApplicationPort for OrchestratorContext {
    async fn run_editing(
        &self,
        input: CanvasEditingNodeApplicationInput,
        worker: &dyn CanvasNodeWorkerPort,
        host_port: &dyn CanvasEditingNodeHostPort,
    ) -> Result<CanvasRunSummary, AppError> {
        let prepared = worker
            .prepare_node(
                input.user_id,
                PrepareCanvasNodeInput {
                    target: CanvasNodeTarget {
                        project_id: input.project_id,
                        graph_id: input.graph_id,
                        node_id: input.node_id,
                    },
                    workflow_run_id: input.shared_run.map(|run| run.workflow_run_id),
                    expected_graph_version: input.shared_run.map(|run| run.graph_version),
                    preparation: CanvasNodePreparation::Edit,
                },
            )
            .await?;
        let PreparedCanvasNodeInput::Editing(node) = prepared.input else {
            return Err(AppError::ConfigError(
                "Canvas Worker 返回的编辑节点类型不一致".into(),
            ));
        };
        let step_key = crate::canvas::canvas_node_step_key(input.node_id)
            .map_err(AppError::InvalidArgument)?;
        let mut checkpoint = match &node {
            CanvasEditingNodeInput::ExtractFrame(node) => serde_json::to_value(node)?,
            CanvasEditingNodeInput::TrimVideo(node) => serde_json::to_value(node)?,
            CanvasEditingNodeInput::AssembleVideo(node) => serde_json::to_value(node)?,
        };
        checkpoint["project_id"] = json!(input.project_id);
        checkpoint["graph_id"] = json!(input.graph_id);
        checkpoint["node_id"] = json!(input.node_id);
        let mut lifecycle = self
            .start_canvas_node_execution(
                input.project_id,
                input.graph_id,
                prepared.graph_version,
                &input.mode,
                step_key,
                checkpoint,
                input.shared_run.map(|run| CanvasNodeRunHandle {
                    workflow_run_id: run.workflow_run_id,
                    finalize_on_success: run.finalize_on_success,
                    graph_version: run.graph_version,
                }),
            )
            .await?;
        let result = async {
            let started = worker
                .apply_media_artifact(
                    input.user_id,
                    lifecycle.media_artifact_input(input.node_id, CanvasMediaArtifactAction::Begin),
                )
                .await?;
            lifecycle.generation_spec_id = Some(started.generation_spec_id);
            let workflow_run_id = Some(lifecycle.run.workflow_run_id);
            let step_key =
                canvas_editing_step_key(input.node_id).map_err(AppError::InvalidArgument)?;
            let previous = self
                .load_completed_workflow_checkpoint(
                    workflow_run_id,
                    &step_key,
                    &lifecycle.input_json,
                )
                .await?;
            let generated_id = if let Some(previous) = previous {
                previous
                    .checkpoint_json
                    .as_ref()
                    .and_then(|value| value["generated_id"].as_i64())
                    .filter(|id| *id > 0)
                    .ok_or_else(|| AppError::InvalidState {
                        current: step_key,
                        operation: "复用画布编辑产物".into(),
                    })?
            } else {
                let generated_id =
                    render_edit(host_port, &input, lifecycle.run.workflow_run_id, node).await?;
                self.save_completed_workflow_checkpoint(CompletedWorkflowCheckpointInput {
                    workflow_run_id,
                    step_key,
                    step_order: 1,
                    input_fingerprint_json: lifecycle.input_json.clone(),
                    checkpoint_json: Some(json!({"generated_id": generated_id})),
                })
                .await?;
                generated_id
            };
            self.finish_canvas_media_node(
                &lifecycle,
                worker,
                input.user_id,
                input.node_id,
                generated_id,
            )
            .await
        }
        .await;
        match result {
            Ok(summary) => Ok(summary),
            Err(primary) => self.finish_canvas_node_error(lifecycle, primary).await,
        }
    }
}

async fn render_edit(
    host_port: &dyn CanvasEditingNodeHostPort,
    input: &CanvasEditingNodeApplicationInput,
    workflow_run_id: i64,
    node: CanvasEditingNodeInput,
) -> Result<i64, AppError> {
    let project_id = input.project_id;
    let user_id = input.user_id;
    match node {
        CanvasEditingNodeInput::ExtractFrame(node) => {
            let output = host_port
                .extract_frame(CanvasExtractFrameHostInput {
                    user_id,
                    project_id,
                    workflow_run_id,
                    video_id: node.video_id,
                    frame_kind: node.frame_kind,
                    at_secs: node.at_secs,
                })
                .await?;
            Ok(output.generated_image_id)
        }
        CanvasEditingNodeInput::TrimVideo(node) => {
            let output = host_port
                .trim_video(CanvasTrimVideoHostInput {
                    user_id,
                    project_id,
                    workflow_run_id,
                    video_id: node.video_id,
                    start_secs: node.start_secs,
                    end_secs: node.end_secs,
                })
                .await?;
            Ok(output.generated_video_id)
        }
        CanvasEditingNodeInput::AssembleVideo(node) => {
            let output = host_port
                .assemble_videos(CanvasAssembleVideosHostInput {
                    user_id,
                    project_id,
                    workflow_run_id,
                    video_ids: node.video_ids,
                    title: node.title,
                })
                .await?;
            Ok(output.generated_video_id)
        }
    }
}
