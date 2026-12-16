pub mod branch_plan;
pub mod context;
pub mod json;
pub mod persist;
mod projection;
pub mod prompt;
pub mod source_sync;

pub use context::{
    GalgameChapterAdaptation, GalgamePipelinePromptContext, GalgamePipelineSourceSpan,
};
pub use projection::galgame_adaptation_projection;
