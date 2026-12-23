use a4n_canvas_contract::{
    CanvasNodeApplicationInput, CanvasNodeWorkerPort,
    media_node::{CANVAS_IMAGE_GENERATION_COMMAND, CanvasNodePreparation, PreparedCanvasNodeInput},
};
use a4n_canvas_host_contract::CanvasImageNodeApplicationPort;
use a4n_domain::image::IMAGE_TYPE_CANVAS;
use a4n_error::AppError;
use a4n_image_contract::ImageGenerationRequest;
use serde_json::json;

use crate::{
    OrchestratorContext,
    media::{
        ImageGenerationExecutionInput, ImageGenerationHostPort, ImageGenerationProgress,
        ImageGenerationWorkflowBinding,
    },
};

#[async_trait::async_trait]
impl CanvasImageNodeApplicationPort for OrchestratorContext {
    async fn run_image(
        &self,
        input: CanvasNodeApplicationInput,
        worker: &dyn CanvasNodeWorkerPort,
        host_port: &dyn ImageGenerationHostPort,
        progress: &ImageGenerationProgress<'_>,
    ) -> Result<a4n_api_contract::canvas::CanvasRunSummary, AppError> {
        let prepared = worker
            .prepare_node(
                input.user_id,
                input.prepare_node(CanvasNodePreparation::GenerateImage),
            )
            .await?;
        let PreparedCanvasNodeInput::Image(image_input) = prepared.input else {
            return Err(AppError::ConfigError(
                "Canvas Worker 返回的图片节点类型不一致".into(),
            ));
        };
        let input_json = json!({
            "project_id": input.project_id,
            "graph_id": input.graph_id,
            "node_id": input.node_id,
            "prompt": image_input.prompt,
            "config_id": image_input.config_id,
            "width": image_input.width,
            "height": image_input.height,
            "canvas_text_asset_id": image_input.canvas_text_asset_id,
            "source_node_ids": image_input.source_node_ids,
        });
        let mut lifecycle = self
            .start_canvas_node_execution(
                &input,
                prepared.graph_version,
                input_json,
                a4n_canvas_contract::CanvasGraphNodeExecutionKind::GenerateImage
                    .generation_package(),
            )
            .await?;

        let result = async {
            lifecycle.begin_media_artifact(worker).await?;
            let config = host_port
                .resolve_image_config(image_input.config_id)
                .await?;
            let metadata_json = Some(json!({
                "config_id": config.id,
                "backend": config.backend,
                "image_type": IMAGE_TYPE_CANVAS,
                "canvas": {
                    "graph_id": input.graph_id,
                    "node_id": input.node_id,
                    "workflow_run_id": lifecycle.run.workflow_run_id,
                    "source_node_ids": image_input.source_node_ids,
                },
                "source": "video_canvas",
            }));
            let outcome = self
                .run_image_generation_validated(
                    host_port,
                    ImageGenerationExecutionInput {
                        requested_by_user_id: input.user_id,
                        project_id: input.project_id,
                        chapter_id: None,
                        image_type: IMAGE_TYPE_CANVAS.to_string(),
                        command: CANVAS_IMAGE_GENERATION_COMMAND.to_string(),
                        file_extra: None,
                        file_context: "图片文件".to_string(),
                        width: image_input.width,
                        height: image_input.height,
                        request: ImageGenerationRequest {
                            prompt: image_input.prompt.clone(),
                            width: image_input.width,
                            height: image_input.height,
                            model: config.model.clone(),
                            reference_images: Vec::new(),
                        },
                        config,
                        panel_id: None,
                        metadata_json,
                        runtime_config_snapshot: host_port.runtime_config_snapshot(),
                        workflow: ImageGenerationWorkflowBinding::Attached {
                            workflow_run_id: lifecycle.run.workflow_run_id,
                        },
                    },
                    progress,
                )
                .await?;
            self.finish_canvas_media_node(&lifecycle, worker, outcome.summary.id)
                .await
        }
        .await;

        match result {
            Ok(summary) => Ok(summary),
            Err(primary) => self.finish_canvas_node_error(lifecycle, primary).await,
        }
    }
}
