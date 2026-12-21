mod host_port;

use a4n_canvas_contract::CanvasNodeApplicationInput;

use super::super::CanvasRunSummary;
use crate::state::AppState;

use host_port::RuntimeCanvasEditingNodeHostPort;

pub(in crate::actions::canvas_workflow) async fn run_canvas_editing_node(
    state: &AppState,
    input: CanvasNodeApplicationInput,
) -> Result<CanvasRunSummary, String> {
    let host_port = RuntimeCanvasEditingNodeHostPort::new(state);
    state
        .canvas_editing_application()
        .run_editing(input, state.canvas_node_worker(), &host_port)
        .await
        .map_err(|error| error.to_string())
}
