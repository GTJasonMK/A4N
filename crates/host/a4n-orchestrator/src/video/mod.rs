mod provider;
// 视频生成域：章节视频提示词与视频产物管理。

mod chapter_video_generation;
mod chapter_video_request_rules;
mod config;
mod contracts;
mod errors;
mod generation;

mod job_status_rules;
mod library;

mod prompts;
pub(crate) use prompts::json::output_schema as prompt_output_schema;

mod records;
mod reference_media_generation;
mod reference_media_rules;
mod source;
mod tail_frame_rules;

#[cfg(test)]
mod facade_tests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
pub(in crate::video) use test_support::{
    test_video_orchestrator, test_video_orchestrator_with_llm,
};

// 子模块通过 `use crate::video::{...}` / `super::` 共享的类型与错误映射。
#[cfg(test)]
pub(in crate::video) use a4n_error::AppError;

pub(crate) use a4n_video::ensure_provider_generation_run_updated;
#[cfg(test)]
pub(in crate::video) use a4n_video_contract::chapter_generation::BOUNDARY_FRAME_PROMPT_CONTRACT_VERSION;
pub(in crate::video) use a4n_video_contract::chapter_generation::ProviderGenerationWorkflow;
pub(in crate::video) use contracts::ProjectChapterVideoSource;
#[cfg(test)]
pub(in crate::video) use contracts::{
    CHAT_VIDEO_CONTRACT_VERSION, FIRST_FRAME_CHAIN_CONTRACT_VERSION,
    FRAME_SEGMENT_PLAN_CONTRACT_VERSION,
};
pub(crate) use contracts::{ChapterVideoPromptOptions, ChapterVideoSource};
pub(in crate::video) use contracts::{
    ChapterVideoPromptStageInput, ChapterVideoSourceContext, VIDEO_PROMPT_CHECKPOINT_STAGE_CODE,
    VideoPromptChunk, VideoPromptProgress, VideoPromptProgressUpdate,
};
pub(in crate::video) use job_status_rules::{
    active_provider_job_id, canvas_video_workflow_context, has_active_provider_job,
    is_canvas_video_record,
};
pub(crate) use job_status_rules::{
    can_adopt_authoritative_video_completion, ensure_positive_generated_video_id,
    ensure_positive_project_id_for_video, ensure_positive_video_prompt_id,
    normalized_provider_job_id, required_generated_video_failure_message, required_provider_job_id,
    validate_generated_video_waiting_status,
};
pub(crate) use library::{
    image_type_rank, is_video_reference_image_candidate, resolve_video_reference_image_project_ids,
    video_reference_scope_rank,
};
pub(in crate::video) use prompts::application::{
    GenerateChapterVideoPromptInput, VideoPromptApplicationContext,
};
pub(crate) use prompts::application::{
    validate_video_final_prompt_generation_options, validate_video_frame_prompt_generation_options,
    validate_video_segment_plan_generation_options,
};
pub(in crate::video) use prompts::generation::generate_inserted_segment_draft;
pub(crate) use prompts::workflow::video_prompt_workflow_run_input;
pub(in crate::video) use provider::execution::VideoGenerationCheckpointContext;
pub(in crate::video) use provider::execution::{
    VIDEO_GENERATION_PROGRESS_TOTAL, VideoGenerationProgress, VideoProviderExecutionInput,
};
pub(crate) use provider::execution::{VideoProviderPollOutcome, VideoProviderPollScope};
pub(in crate::video) use provider::prompt_text_rules::{
    MIN_PROVIDER_MOTION_PROMPT_CHARS, validate_provider_model_text,
};
pub(in crate::video) use provider::request_rules::{
    MAX_CLIPROXY_VIDEO_REFERENCE_IMAGES, ensure_newapi_first_frame_image_supported,
    provider_image_binding_violation_messages,
};
pub(crate) use provider::workflow_rules::{
    video_provider_progress_workflow_run_input, video_provider_workflow_business_key,
    video_provider_workflow_fingerprint,
};
pub(in crate::video) use reference_media_rules::MIN_PROVIDER_VISUAL_PROMPT_CHARS;
pub(crate) use reference_media_rules::validate_reference_media_start_input;
pub(crate) use tail_frame_rules::video_shot_number;

pub(in crate::video) use crate::OrchestratorContext;
#[cfg(test)]
pub(in crate::video) use tokio_util::sync::CancellationToken;

pub(crate) use self::config::validate_video_duration_for_provider_config_secs;
pub(in crate::video) use self::config::{
    ARK_VIDEO_BACKEND, CLIPROXY_OPENAI_VIDEO_BACKEND, GEMINI_VEO_VIDEO_BACKEND,
    NEWAPI_VIDEO_BACKEND, OPENAI_CHAT_VIDEO_BACKEND, OPENAI_COMPATIBLE_VIDEO_BACKEND,
    SEEDANCE2_VIDEO_BACKEND, duration_capability_for_provider_config,
};

pub(crate) use errors::video_db_error;
pub(in crate::video) use errors::video_llm_step_error;
pub(crate) use records::{VideoGenerationRecordInput, generated_video_summary};

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(in crate::video) use tests::{
    insert_derived_video_project, insert_video_chapter_without_shooting_script,
    insert_video_project,
};
