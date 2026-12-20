mod contracts;
#[cfg(test)]
mod sync;
mod trace;

pub(in crate::video) use contracts::VideoPromptGenerationTrace;
#[cfg(test)]
pub(in crate::video) use contracts::{
    NewChapterVideoPrompt, NewChapterVideoPromptInput, PromptWorkflowMode, new_prompt_draft,
};
pub(in crate::video) use trace::prepare_generation_trace;
