use a4n_api_contract::canvas::CanvasRunSummary;
use a4n_canvas_contract::{
    CanvasGraphExecutionHostPort, CanvasGraphNodeExecutionKind, CanvasNodeApplicationInput,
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
        kind: CanvasGraphNodeExecutionKind,
        input: CanvasNodeApplicationInput,
    ) -> Result<CanvasRunSummary, String> {
        match kind {
            CanvasGraphNodeExecutionKind::RenderText | CanvasGraphNodeExecutionKind::LlmText => {
                let llm = RuntimeCanvasTextGenerationLlmPort::new(self.state);
                let llm_port = (kind == CanvasGraphNodeExecutionKind::LlmText)
                    .then_some(&llm as &dyn CanvasTextGenerationLlmPort);
                self.state
                    .canvas_text_application()
                    .run_text(input, self.state.canvas_node_worker(), llm_port)
                    .await
                    .map_err(|error| error.to_string())
            }
            CanvasGraphNodeExecutionKind::GenerateImage => {
                run_canvas_generate_image_node(self.state, input).await
            }
            CanvasGraphNodeExecutionKind::GenerateVideo => {
                run_canvas_generate_video_node(self.state, input).await
            }
            CanvasGraphNodeExecutionKind::ExtractFrame
            | CanvasGraphNodeExecutionKind::TrimVideo
            | CanvasGraphNodeExecutionKind::AssembleVideo => {
                run_canvas_editing_node(self.state, input).await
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
        }
    }
}
