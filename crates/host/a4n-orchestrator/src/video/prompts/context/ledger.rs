use a4n_prompt::rendering::PromptRenderer;

use a4n_domain::source_text_hash as source_content_sha256;
use a4n_llm_context::LlmContextManifest;

use super::super::super::ChapterVideoSourceContext;

mod contracts;
mod dependencies;
mod manifest;
pub(in crate::video) use a4n_video_host_contract::model_call::VideoContextPreviousOutput;
pub(in crate::video) use dependencies::record_prompt_dependencies;

pub(in crate::video) use contracts::{
    VIDEO_PREVIOUS_OUTPUT_SHOOTING_SCRIPT, VideoContextManifestInput,
};
pub(in crate::video) use manifest::build_video_context_manifest;

#[cfg(test)]
mod tests;
