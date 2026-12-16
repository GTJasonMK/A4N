use a4n_domain::video_prompt as chapter_video_prompt;
use serde_json::Value;

mod boundary_frame_rules;
mod chain_rules;
mod first_frame_chain_rules;
mod request_rules;
mod storyboard_frame_rules;

pub use boundary_frame_rules::*;
pub use chain_rules::*;
pub use first_frame_chain_rules::*;
pub use request_rules::*;
pub use storyboard_frame_rules::*;

pub const FRAME_SEGMENT_PLAN_CONTRACT_VERSION: &str = "video_execution_contract_v5";
pub const BOUNDARY_FRAME_PROMPT_CONTRACT_VERSION: &str = "boundary_frame_segment_local_v4";
pub const FIRST_FRAME_CHAIN_CONTRACT_VERSION: &str = "first_frame_chain_execution_v4";
pub const CHAT_VIDEO_CONTRACT_VERSION: &str = "chat_video_execution_v4";
pub const STORYBOARD_PROMPT_CONTRACT_VERSION: &str = "storyboard_execution_unit_v2";
pub const STORYBOARD_VIDEO_PROMPT_CONTRACT_VERSION: &str = "storyboard_execution_video_v2";

pub fn video_prompt_source_content_hash(metadata: Option<&Value>) -> Option<&str> {
    metadata?
        .get("video_execution_identity")?
        .get("source_content_sha256")?
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

pub fn expected_contract_version(
    expected_workflow_mode: &str,
    prompt_type: &str,
) -> Option<&'static str> {
    match (expected_workflow_mode, prompt_type) {
        (
            chapter_video_prompt::WORKFLOW_MODE_SHARED_SEGMENT_PLAN,
            chapter_video_prompt::PROMPT_TYPE_FRAME_SEGMENT_PLAN,
        )
        | (
            chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES,
            chapter_video_prompt::PROMPT_TYPE_VIDEO,
        ) => Some(FRAME_SEGMENT_PLAN_CONTRACT_VERSION),
        (
            chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES,
            chapter_video_prompt::PROMPT_TYPE_FRAME,
        )
        | (
            chapter_video_prompt::WORKFLOW_MODE_CHAT_VIDEO,
            chapter_video_prompt::PROMPT_TYPE_CHAT_VIDEO_FRAME,
        ) => Some(BOUNDARY_FRAME_PROMPT_CONTRACT_VERSION),
        (
            chapter_video_prompt::WORKFLOW_MODE_FIRST_FRAME_CHAIN,
            chapter_video_prompt::PROMPT_TYPE_FIRST_FRAME | chapter_video_prompt::PROMPT_TYPE_VIDEO,
        ) => Some(FIRST_FRAME_CHAIN_CONTRACT_VERSION),
        (
            chapter_video_prompt::WORKFLOW_MODE_CHAT_VIDEO,
            chapter_video_prompt::PROMPT_TYPE_VIDEO,
        ) => Some(CHAT_VIDEO_CONTRACT_VERSION),
        (
            chapter_video_prompt::WORKFLOW_MODE_STORYBOARD,
            chapter_video_prompt::PROMPT_TYPE_STORYBOARD,
        ) => Some(STORYBOARD_PROMPT_CONTRACT_VERSION),
        (
            chapter_video_prompt::WORKFLOW_MODE_STORYBOARD,
            chapter_video_prompt::PROMPT_TYPE_VIDEO,
        ) => Some(STORYBOARD_VIDEO_PROMPT_CONTRACT_VERSION),
        _ => None,
    }
}
