mod checkpoint;
mod final_model;
mod frame_chain;
mod frame_routes;
mod inserted_segment;
mod progress;
mod render_restore;
mod segment_plan_model;
mod segment_route;
#[cfg(test)]
mod tests;

#[cfg(test)]
use super::super::super::FRAME_SEGMENT_PLAN_CONTRACT_VERSION;
use super::super::super::{
    ChapterVideoPromptStageInput, OrchestratorContext, VideoPromptChunk, VideoPromptProgress,
};
use super::super::context::{validate_prompt_options, video_source_metadata};
#[cfg(test)]
use super::super::json::VideoFramePrompt;
#[cfg(test)]
use super::super::json::{VideoSegmentPlan, VideoShootingScriptProjection};
use super::super::store::VideoPromptGenerationTrace;
use super::{
    FieldMilestone, ProgressSpan, RenderedVideoPromptTrace, StructuredJsonProgressSpec,
    VideoPromptLlmCallTraceContext, VideoPromptRenderInput, VideoPromptStepProgress,
    build_video_prompt_request_with_call_trace, render_and_chat_trace_with_context,
    report_video_prompt_checkpoint, report_video_prompt_item_committed,
    report_video_prompt_progress,
};
#[cfg(test)]
use a4n_domain::prompt_language::PromptOutputLanguage;
use a4n_error::AppError;
#[cfg(test)]
use a4n_video_contract::chapter_generation::BOUNDARY_FRAME_PROMPT_CONTRACT_VERSION;

#[cfg(test)]
pub(in crate::video) use self::checkpoint::video_execution_chain_identity;
pub(in crate::video) use self::checkpoint::video_segment_execution_identity;
use self::checkpoint::*;
use self::frame_chain::{
    SharedSegmentPlanInput, generate_chapter_frame_prompt_chain, generate_shared_segment_plan,
};
pub(in crate::video) use self::inserted_segment::generate_inserted_segment_draft;
use self::progress::*;
use self::render_restore::*;
pub(in crate::video) use a4n_video_host_contract::segment_plan::video_projection_from_shooting_script;
#[cfg(test)]
use a4n_video_record_worker::prompt_output::frame_prompt_with_style_template;
