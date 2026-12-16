use a4n_canvas_record_worker_contract::text_node::{
    CanvasTextNodePreparation, PrepareCanvasTextNodeInput, PreparedCanvasTextModel,
    PreparedCanvasTextNode,
};
use a4n_worker_db_adapter::map_app_error;
use serde_json::json;

use self::input::{build_canvas_llm_text_input, build_canvas_rendered_prompt};
use self::request::build_canvas_llm_text_request;
use super::{CanvasRecordWorker, ProjectAccessRole, WorkerFailure};

mod input;
mod publication;
mod request;

impl CanvasRecordWorker {
    pub async fn prepare_text_node(
        &self,
        user_id: i64,
        input: PrepareCanvasTextNodeInput,
    ) -> Result<PreparedCanvasTextNode, WorkerFailure> {
        let target = input.target;
        let preview = matches!(
            &input.preparation,
            CanvasTextNodePreparation::Model { preview: true, .. }
        );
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
            .verify_project_permission(target.project_id, user_id, role)
            .await?;
        let (document, checkpoints) = self
            .node_execution_document(target, input.expected_graph_version, input.workflow_run_id)
            .await?;
        let node = document
            .nodes
            .iter()
            .find(|node| node.id == target.node_id)
            .ok_or_else(|| {
                WorkerFailure::not_found(format!("画布节点不存在: {}", target.node_id))
            })?;
        let (input_json, model) = match (&input.preparation, node.node_kind.as_str()) {
            (CanvasTextNodePreparation::Render, "RenderTextNode") => {
                let rendered =
                    build_canvas_rendered_prompt(node, &document, checkpoints.as_deref())
                        .map_err(WorkerFailure::invalid_request)?;
                (
                    json!({
                        "project_id": target.project_id, "graph_id": target.graph_id, "node_id": target.node_id,
                        "prompt_kind": rendered.prompt_kind, "prompt_text": rendered.prompt_text,
                        "canvas_text_asset_id": rendered.canvas_text_asset_id, "source_node_ids": rendered.source_node_ids,
                    }),
                    None,
                )
            }
            (CanvasTextNodePreparation::Model { definition, .. }, "LlmTextNode") => {
                let plan = build_canvas_llm_text_input(node, &document, checkpoints.as_deref())
                    .map_err(WorkerFailure::invalid_request)?;
                let request =
                    build_canvas_llm_text_request(&input, &plan, definition.as_ref().clone())
                        .map_err(WorkerFailure::invalid_request)?;
                (
                    json!({
                        "project_id": target.project_id, "graph_id": target.graph_id, "node_id": target.node_id,
                        "output_kind": plan.output_kind, "config_id": plan.config_id,
                        "temperature": plan.temperature, "max_tokens": plan.max_tokens,
                        "canvas_text_asset_id": plan.canvas_text_asset_id, "source_node_ids": plan.source_node_ids,
                        "prompt_definition": definition, "source_context": plan.source_context, "instruction": plan.instruction,
                    }),
                    Some(PreparedCanvasTextModel {
                        config_id: plan.config_id,
                        request: request.snapshot_value().map_err(map_app_error)?,
                    }),
                )
            }
            _ => {
                return Err(WorkerFailure::invalid_request(format!(
                    "画布文本执行入口与节点类型不一致: {}",
                    node.node_kind
                )));
            }
        };
        Ok(PreparedCanvasTextNode {
            graph_version: document.graph.version,
            node_config: node.config_json.clone(),
            input_json,
            model,
        })
    }
}
