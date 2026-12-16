use a4n_api_contract::canvas::CanvasRunSummary;
use a4n_canvas_contract::{
    CanvasEditingNodeRun, CanvasGraphExecutionHostPort, CanvasGraphNodeExecutionInput,
    CanvasGraphNodeExecutionKind, CanvasNodeRun, CanvasTextNodeApplicationInput,
};
use a4n_canvas_host_contract::CanvasTextGenerationLlmPort;
use async_trait::async_trait;

use crate::{
    actions::canvas_workflow::{
        media_nodes::{
            run_canvas_editing_node, run_canvas_generate_image_node, run_canvas_generate_video_node,
        },
        text_nodes::RuntimeCanvasTextGenerationLlmPort,
    },
    state::AppState,
};

pub(super) struct RuntimeCanvasGraphExecutionHostPort<'a> {
    state: &'a AppState,
}

impl<'a> RuntimeCanvasGraphExecutionHostPort<'a> {
    pub(super) fn new(state: &'a AppState) -> Self {
        Self { state }
    }
}

#[async_trait]
impl CanvasGraphExecutionHostPort for RuntimeCanvasGraphExecutionHostPort<'_> {
    async fn execute_node(
        &self,
        input: CanvasGraphNodeExecutionInput,
    ) -> Result<CanvasRunSummary, String> {
        let summary = match input.kind {
            CanvasGraphNodeExecutionKind::RenderText | CanvasGraphNodeExecutionKind::LlmText => {
                let llm = RuntimeCanvasTextGenerationLlmPort::new(self.state);
                let llm_port = (input.kind == CanvasGraphNodeExecutionKind::LlmText)
                    .then_some(&llm as &dyn CanvasTextGenerationLlmPort);
                self.state
                    .canvas_text_application()
                    .run_text(
                        CanvasTextNodeApplicationInput {
                            user_id: input.user_id,
                            project_id: input.project_id,
                            graph_id: input.graph_id,
                            node_id: input.node_id,
                            shared_run: Some(input.shared_run),
                            mode: input.mode,
                        },
                        self.state.canvas_node_worker(),
                        llm_port,
                    )
                    .await
                    .map_err(|error| error.to_string())
            }
            CanvasGraphNodeExecutionKind::GenerateImage => {
                run_canvas_generate_image_node(
                    self.state,
                    input.user_id,
                    input.project_id,
                    input.graph_id,
                    input.node_id,
                    Some(CanvasNodeRun {
                        workflow_run_id: input.shared_run.workflow_run_id,
                        finalize_on_success: input.shared_run.finalize_on_success,
                        graph_version: input.graph_version,
                    }),
                    input.mode.as_str(),
                )
                .await
            }
            CanvasGraphNodeExecutionKind::GenerateVideo => {
                run_canvas_generate_video_node(
                    self.state,
                    input.user_id,
                    input.project_id,
                    input.graph_id,
                    input.node_id,
                    Some(CanvasNodeRun {
                        workflow_run_id: input.shared_run.workflow_run_id,
                        finalize_on_success: input.shared_run.finalize_on_success,
                        graph_version: input.graph_version,
                    }),
                    input.mode.as_str(),
                )
                .await
            }
            CanvasGraphNodeExecutionKind::ExtractFrame
            | CanvasGraphNodeExecutionKind::TrimVideo
            | CanvasGraphNodeExecutionKind::AssembleVideo => {
                let editing_run = Some(CanvasEditingNodeRun {
                    workflow_run_id: input.shared_run.workflow_run_id,
                    finalize_on_success: input.shared_run.finalize_on_success,
                    graph_version: input.graph_version,
                });
                run_canvas_editing_node(
                    self.state,
                    input.user_id,
                    input.project_id,
                    input.graph_id,
                    input.node_id,
                    editing_run,
                    input.mode.as_str(),
                )
                .await
            }
            CanvasGraphNodeExecutionKind::Probe
            | CanvasGraphNodeExecutionKind::TextOutput
            | CanvasGraphNodeExecutionKind::ImageOutput
            | CanvasGraphNodeExecutionKind::VideoOutput
            | CanvasGraphNodeExecutionKind::AudioOutput => self
                .state
                .canvas_result_node_application()
                .run_result_node(input, self.state.canvas_node_worker())
                .await
                .map_err(|error| error.to_string()),
        }?;
        Ok(summary)
    }
}
