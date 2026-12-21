use crate::video::VideoDbError;
use a4n_db_models::models::chapter::chapter_video_prompt;
use a4n_domain::video_prompt::ChapterVideoPromptSyncDraft;
use serde_json::Value;

mod identity;
mod orchestration;
mod persistence;
mod preservation;
mod validation;

use identity::{PromptIdentity, PromptScope, prompt_execution_identity};
pub(crate) use orchestration::sync_chapter_video_prompts_in_transaction;
#[cfg(test)]
pub use orchestration::sync_chapter_video_prompts_with_generation_runs;

pub(super) fn validate_prompt_sync_draft(
    project_id: i64,
    chapter_id: i64,
    draft: &ChapterVideoPromptSyncDraft,
) -> Result<(), VideoDbError> {
    validation::validate_prompt_sync_draft(project_id, chapter_id, draft)
}

pub(super) fn generated_prompt_status(prompt_type: &str) -> String {
    match prompt_type {
        chapter_video_prompt::PROMPT_TYPE_FRAME_SEGMENT_PLAN => {
            chapter_video_prompt::STATUS_COMPLETED.to_string()
        }
        _ => chapter_video_prompt::STATUS_PENDING.to_string(),
    }
}
