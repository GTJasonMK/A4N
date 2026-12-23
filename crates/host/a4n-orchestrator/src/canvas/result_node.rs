use a4n_api_contract::canvas::CanvasRunSummary;
use a4n_canvas_contract::{
    CanvasNodeApplicationInput, CanvasNodeWorkerPort, CanvasResultNodeApplicationPort,
    media_node::{CanvasNodePreparation, PreparedCanvasNodeInput},
    result_node::ApplyCanvasResultNodeInput,
};
use a4n_error::AppError;

use crate::OrchestratorContext;

#[async_trait::async_trait]
impl CanvasResultNodeApplicationPort for OrchestratorContext {
    async fn run_result_node(
        &self,
        input: CanvasNodeApplicationInput,
        worker: &dyn CanvasNodeWorkerPort,
    ) -> Result<CanvasRunSummary, AppError> {
        let target = input.target();
        let prepared = worker
            .prepare_node(
                input.user_id,
                input.prepare_node(CanvasNodePreparation::ResolveResult),
            )
            .await?;
        let PreparedCanvasNodeInput::Result(result_node) = prepared.input else {
            return Err(AppError::ConfigError(
                "Canvas Worker 返回的探针或输出节点类型不一致".into(),
            ));
        };
        let lifecycle = self
            .start_canvas_node_execution(
                &input,
                prepared.graph_version,
                result_node.input_fingerprint_json,
                None,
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
