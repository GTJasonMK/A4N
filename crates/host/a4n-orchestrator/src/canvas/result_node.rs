use a4n_api_contract::canvas::CanvasRunSummary;
use a4n_canvas_contract::{
    CanvasGraphNodeExecutionInput, CanvasNodeTarget, CanvasNodeWorkerPort,
    CanvasResultNodeApplicationPort,
    media_node::{CanvasNodePreparation, PrepareCanvasNodeInput, PreparedCanvasNodeInput},
    result_node::ApplyCanvasResultNodeInput,
};
use a4n_error::AppError;

use crate::{OrchestratorContext, canvas::CanvasNodeRunHandle};

#[async_trait::async_trait]
impl CanvasResultNodeApplicationPort for OrchestratorContext {
    async fn run_result_node(
        &self,
        input: CanvasGraphNodeExecutionInput,
        worker: &dyn CanvasNodeWorkerPort,
    ) -> Result<CanvasRunSummary, AppError> {
        let target = CanvasNodeTarget {
            project_id: input.project_id,
            graph_id: input.graph_id,
            node_id: input.node_id,
        };
        let step_key = crate::canvas::canvas_node_step_key(target.node_id)
            .map_err(AppError::InvalidArgument)?;
        let prepared = worker
            .prepare_node(
                input.user_id,
                PrepareCanvasNodeInput {
                    target,
                    workflow_run_id: Some(input.shared_run.workflow_run_id),
                    expected_graph_version: Some(input.graph_version),
                    preparation: CanvasNodePreparation::ResolveResult,
                },
            )
            .await?;
        let PreparedCanvasNodeInput::Result(result_node) = prepared.input else {
            return Err(AppError::ConfigError(
                "Canvas Worker 返回的探针或输出节点类型不一致".into(),
            ));
        };
        let lifecycle = self
            .start_canvas_node_execution(
                target.project_id,
                target.graph_id,
                prepared.graph_version,
                &input.mode,
                step_key,
                result_node.input_fingerprint_json,
                Some(CanvasNodeRunHandle {
                    workflow_run_id: input.shared_run.workflow_run_id,
                    graph_version: input.shared_run.graph_version,
                    finalize_on_success: input.shared_run.finalize_on_success,
                }),
            )
            .await?;
        let result = async {
            let artifacts = worker
                .apply_result_node(
                    input.user_id,
                    ApplyCanvasResultNodeInput {
                        target,
                        graph_version: lifecycle.run.graph_version,
                        workflow_run_id: lifecycle.run.workflow_run_id,
                        value: result_node.value,
                    },
                )
                .await?;
            self.finish_canvas_node_with_artifacts(&lifecycle, artifacts)
                .await
        }
        .await;
        match result {
            Ok(summary) => Ok(summary),
            Err(error) => self.finish_canvas_node_error(lifecycle, error).await,
        }
    }
}
