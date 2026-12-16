use a4n_domain::media::GeneratedVideoRecord;
use a4n_error::AppError;

use a4n_api_contract::video::{GenerateChapterVideoInput, PreviewChapterVideoPromptOverrideInput};
use a4n_service_protocol::GenerationArtifactRef;
use a4n_video::{
    ProviderImageInputTransport, VideoGenerationRequest,
    append_video_request_prompt_length_context, provider_request_snapshot_value,
    video_request_prompt_length_context,
};
use a4n_video_host_contract::preparation::{
    PrepareChapterVideoInput, PreparedChapterVideo, PreviewReferenceImages,
};
use a4n_video_host_contract::{
    ChapterVideoGenerationHostPort, ChapterVideoImageInput, ChapterVideoPreviewHostPort,
    ChapterVideoRequestPreview, VideoProviderRequestInput, VideoProviderValidationMode,
};
use serde_json::json;

use crate::OrchestratorContext;

use super::chapter_video_request_rules::{
    ChapterVideoProviderRequestContext, ProviderPromptImageBinding, append_provider_input_note,
    apply_chapter_video_prompt_preview_override,
    build_video_generation_provider_prompt_with_renderer, chapter_video_provider_descriptor,
    enforce_provider_image_binding_contract, enforce_provider_prompt_length_contract,
    provider_specific_negative_prompt, sanitized_chapter_video_request_for_snapshot,
};
use super::{
    NEWAPI_VIDEO_BACKEND, ProviderGenerationWorkflow, VIDEO_GENERATION_PROGRESS_TOTAL,
    VideoGenerationProgress, VideoGenerationRecordInput, VideoProviderExecutionInput,
    ensure_newapi_first_frame_image_supported, validate_video_duration_for_provider_config_secs,
};

struct PreparedChapterVideoGeneration {
    user_id: i64,
    project_id: i64,
    chapter_id: i64,
    context: ChapterVideoProviderRequestContext,
    staging_artifacts: Vec<GenerationArtifactRef>,
}

include!("generation.rs");
