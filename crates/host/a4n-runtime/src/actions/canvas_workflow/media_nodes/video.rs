use a4n_canvas_contract::CanvasNodeApplicationInput;

use crate::{AppState, actions::video_generation::RuntimeVideoProviderHostPort};

use super::super::CanvasRunSummary;

pub(in crate::actions::canvas_workflow) async fn run_canvas_generate_video_node(
    state: &AppState,
    input: CanvasNodeApplicationInput,
) -> Result<CanvasRunSummary, String> {
    let host_port = RuntimeVideoProviderHostPort::new(state);
    state
        .canvas_video_application()
        .run_video(input, state.canvas_node_worker(), &host_port)
        .await
        .map_err(|error| error.to_string())
}
