mod context;

#[cfg(test)]
use serde_json::Value;

#[cfg(test)]
use crate::video::{
    BOUNDARY_FRAME_PROMPT_CONTRACT_VERSION, CHAT_VIDEO_CONTRACT_VERSION,
    FIRST_FRAME_CHAIN_CONTRACT_VERSION, FRAME_SEGMENT_PLAN_CONTRACT_VERSION,
};
#[cfg(test)]
use a4n_domain::prompt_language::PromptOutputLanguage;

#[cfg(test)]
use super::contracts::PromptGenerationContextForWorkflow;

#[cfg(test)]
use a4n_video_contract::video_execution_segment_lineage_matches;
#[cfg(test)]
pub(super) use a4n_video_host_contract::prompt_context::prompt_matches_generation_context_for_workflow;
#[cfg(test)]
use a4n_video_host_contract::prompt_context::reference_ids_match;
pub(in crate::video) use context::expected_contract_version;
pub(in crate::video) use context::video_execution_segment_identity_matches;

#[cfg(test)]
include!("tests.rs");
