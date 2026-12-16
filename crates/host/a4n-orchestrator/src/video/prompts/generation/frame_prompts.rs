mod checkpoint;
mod final_model;
mod frame_chain;
mod frame_routes;
mod inserted_segment;
mod prepared;
mod progress;
mod prompt_output;
mod render_restore;
mod reuse;
mod segment_plan_model;
mod segment_route;
#[cfg(test)]
mod tests;

use super::super::super::library::available_video_image_ids;
use super::super::super::{
    ChapterVideoPromptOptions, ChapterVideoPromptStageInput, ChapterVideoSourceContext,
    FRAME_SEGMENT_PLAN_CONTRACT_VERSION, OrchestratorContext, VideoPromptChunk,
    VideoPromptProgress,
};
use super::super::context::{
    VIDEO_PREVIOUS_OUTPUT_SHOOTING_SCRIPT, VideoContextManifestInput, VideoContextPreviousOutput,
    VideoPlanningPromptContext, build_final_video_context_manifest,
    build_segment_plan_for_shot_user, build_video_context_manifest, validate_prompt_options,
    video_source_metadata,
};
use super::super::json::{
    VideoFramePrompt, VideoFramePromptDefaults, VideoSegmentPlan, VideoShootingScriptProjection,
};
use super::super::store::{NewChapterVideoPrompt, VideoPromptGenerationTrace};
use super::{
    FieldMilestone, ProgressSpan, RenderedVideoPromptTrace, StructuredJsonProgressSpec,
    VideoPromptLlmCallTraceContext, VideoPromptRenderInput, VideoPromptStepProgress,
    build_video_prompt_request_with_call_trace, render_and_chat_trace_with_context,
    report_video_prompt_checkpoint, report_video_prompt_item_committed,
    report_video_prompt_progress,
};
use a4n_domain::prompt_language::PromptOutputLanguage;
use a4n_domain::source_spans::SourceSpan;
use a4n_error::AppError;
#[cfg(test)]
use a4n_video_contract::chapter_generation::BOUNDARY_FRAME_PROMPT_CONTRACT_VERSION;

use self::checkpoint::*;
pub(in crate::video) use self::checkpoint::{
    video_execution_chain_identity, video_segment_execution_identity,
};
use self::frame_chain::{
    SharedSegmentPlanInput, generate_chapter_frame_prompt_chain, generate_shared_segment_plan,
};
pub(in crate::video) use self::inserted_segment::generate_inserted_segment_draft;
pub(in crate::video) use self::prepared::{PreparedVideoPromptInputs, ReusableSegmentPlan};
use self::prepared::{
    SHARED_SEGMENT_PLAN_CONTEXT, SHARED_SEGMENT_PLAN_CONTRACT_VERSION, SHARED_SEGMENT_PLAN_TITLE,
};
use self::progress::*;
use self::prompt_output::*;
use self::render_restore::*;
use self::reuse::*;
pub(in crate::video) use a4n_video_host_contract::segment_plan::video_projection_from_shooting_script;
#[cfg(test)]
use a4n_video_record_worker::prompt_output::frame_prompt_with_style_template;
