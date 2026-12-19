use a4n_prompt::rendering::PromptRenderer;

use a4n_domain::source_text_hash as source_content_sha256;
use a4n_llm_context::LlmContextManifest;

#[cfg(test)]
use super::super::super::ChapterVideoSourceContext;

#[cfg(test)]
mod contracts;
mod dependencies;
#[cfg(test)]
mod manifest;
#[cfg(test)]
use a4n_video_record_worker::model_request::VideoContextPreviousOutput;
pub(in crate::video) use dependencies::record_prompt_dependencies;

#[cfg(test)]
pub(in crate::video) use contracts::VideoContextManifestInput;
#[cfg(test)]
pub(in crate::video) use manifest::build_video_context_manifest;

#[cfg(test)]
mod tests;
