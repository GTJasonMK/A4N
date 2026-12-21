use a4n_canvas_contract::CanvasNodeApplicationInput;
use a4n_image_host_contract::ImageGenerationProgress;

use crate::{AppState, actions::image_generation::RuntimeImageGenerationHostPort};

use super::super::CanvasRunSummary;

pub(in crate::actions::canvas_workflow) async fn run_canvas_generate_image_node(
    state: &AppState,
    input: CanvasNodeApplicationInput,
) -> Result<CanvasRunSummary, String> {
    let host_port = RuntimeImageGenerationHostPort::new(state);
    state
        .canvas_image_application()
        .run_image(
            input,
            state.canvas_node_worker(),
            &host_port,
            &ImageGenerationProgress::none(),
        )
        .await
        .map_err(|error| error.to_string())
}
