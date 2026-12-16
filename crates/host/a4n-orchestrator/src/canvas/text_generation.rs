mod execution;

#[cfg(test)]
pub(crate) use a4n_canvas_host_contract::{
    CanvasTextGenerationLlmCall, CanvasTextGenerationLlmPort, CanvasTextNodeApplicationPort,
};

#[cfg(test)]
mod tests;
