use std::{borrow::Cow, collections::HashMap};

use a4n_domain::shooting_script::ChapterShootingScriptV2;
use a4n_domain::video_prompt::{ChapterVideoPromptRecord, ChapterVideoPromptSummary};
use a4n_error::AppError;
use a4n_video_contract::chapter_generation::ProviderGenerationWorkflow;
use a4n_video_contract::{
    VideoReferenceMediaRecipeV1, VideoSegmentExecutionRecipeV1, VideoShootingScriptIdentityV1,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::VideoProviderValidationMode;
use super::final_prompt::{FinalVideoPromptHost, GenerateFinalVideoPromptInput};
use super::frame_generation::{FramePromptHost, GenerateFramePromptInput};
use super::segment_plan::{GenerateVideoSegmentPlanInput, SegmentPlanHost};
use super::timeline::{
    GenerateInsertedSegmentInput, InsertedSegmentGenerationResult, InsertedSegmentHost,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepareChapterVideoInput {
    pub project_id: i64,
    pub chapter_id: i64,
    pub prompt_id: i64,
    pub mode: VideoProviderValidationMode,
    pub preview_reference_images: Option<PreviewReferenceImages>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewReferenceImages {
    pub ids: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidateChapterVideosInput {
    pub project_id: i64,
    pub chapter_id: i64,
    pub prompt_ids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolveVideoSegmentRecipeInput {
    pub project_id: i64,
    pub chapter_id: i64,
    pub segment_plan_prompt_id: i64,
    pub source_shot_id: String,
    pub segment_index_in_shot: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedVideoSegmentRecipe {
    pub style: String,
    pub recipe: VideoSegmentExecutionRecipeV1,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidateVideoPromptReferencesInput {
    pub project_id: i64,
    pub chapter_id: i64,
    pub reference_image_ids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepareVideoPromptSourceInput {
    pub project_id: i64,
    pub chapter_id: i64,
    pub writable: bool,
    pub duration_secs_options: Vec<i32>,
    pub duration_capability: Option<Value>,
    pub video_library_image_ids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedVideoPromptSource {
    pub source: VideoPromptMaterialSource<'static>,
    pub variables: HashMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BeginVideoPromptWorkflowInput {
    pub claim: a4n_domain::workflow::ClaimExclusiveWorkflowRunInput,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepareVideoSegmentPlanSourceInput {
    pub project_id: i64,
    pub chapter_id: i64,
    pub source_content_sha256: String,
    pub target_narrative_unit_index: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedVideoSegmentPlanSource {
    pub shooting_script_identity: VideoShootingScriptIdentityV1,
    pub shooting_script: ChapterShootingScriptV2,
    pub source_shot_order: Vec<String>,
    pub source_complete: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepareVideoFrameImageInput {
    pub project_id: i64,
    pub chapter_id: i64,
    pub prompt_id: i64,
    pub generation_source: String,
    pub reference_image_ids: Vec<i64>,
    pub mode: VideoProviderValidationMode,
}

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoundaryFrameImageIds {
    pub first: Option<i64>,
    pub last: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedChapterVideo {
    pub prompt: ChapterVideoPromptRecord,
    pub provider_workflow: ProviderGenerationWorkflow,
    pub source_prompt_type: String,
    pub video_execution_identity: Value,
    pub boundary_frame_ids: BoundaryFrameImageIds,
    pub storyboard_image_id: Option<i64>,
    pub provider_reference_image_ids: Vec<i64>,
    pub provider_reference_image_ids_json: Option<Value>,
    pub prompt_reference_image_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferenceMediaVideoTarget<'a> {
    pub project_id: i64,
    pub chapter_id: i64,
    pub segment_plan_prompt_id: i64,
    pub source_shot_id: Cow<'a, str>,
    pub segment_index_in_shot: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepareReferenceMediaVideoInput<'a> {
    pub target: ReferenceMediaVideoTarget<'a>,
    pub mode: VideoProviderValidationMode,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedReferenceMediaVideo {
    pub segment_number: i32,
    pub video_execution_identity: Value,
    pub duration_secs: i32,
    pub aspect_ratio: String,
    pub media: VideoReferenceMediaRecipeV1,
}

#[async_trait::async_trait]
pub trait VideoPreparationPort: Send + Sync {
    async fn prepare_frame_image(
        &self,
        user_id: i64,
        input: PrepareVideoFrameImageInput,
    ) -> Result<Vec<i64>, AppError>;

    async fn generate_final_video_prompt(
        &self,
        user_id: i64,
        input: GenerateFinalVideoPromptInput<'_>,
        host: &mut dyn FinalVideoPromptHost,
    ) -> Result<ChapterVideoPromptRecord, AppError>;

    async fn generate_frame_prompt(
        &self,
        user_id: i64,
        input: GenerateFramePromptInput<'_>,
        host: &mut dyn FramePromptHost,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError>;

    async fn generate_video_segment_plan(
        &self,
        user_id: i64,
        input: GenerateVideoSegmentPlanInput<'_>,
        host: &mut dyn SegmentPlanHost,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError>;

    async fn generate_inserted_segment_draft(
        &self,
        user_id: i64,
        input: GenerateInsertedSegmentInput,
        host: &mut dyn InsertedSegmentHost,
    ) -> Result<InsertedSegmentGenerationResult, AppError>;

    async fn prepare_chapter_video(
        &self,
        user_id: i64,
        input: PrepareChapterVideoInput,
    ) -> Result<PreparedChapterVideo, AppError>;

    async fn prepare_reference_media_video(
        &self,
        user_id: i64,
        input: PrepareReferenceMediaVideoInput<'_>,
    ) -> Result<PreparedReferenceMediaVideo, AppError>;

    async fn validate_chapter_videos(
        &self,
        user_id: i64,
        input: ValidateChapterVideosInput,
    ) -> Result<Vec<i64>, AppError>;

    async fn resolve_video_segment_recipe(
        &self,
        user_id: i64,
        input: ResolveVideoSegmentRecipeInput,
    ) -> Result<ResolvedVideoSegmentRecipe, AppError>;

    async fn validate_video_prompt_references(
        &self,
        user_id: i64,
        input: ValidateVideoPromptReferencesInput,
    ) -> Result<(), AppError>;

    async fn prepare_video_prompt_source(
        &self,
        user_id: i64,
        input: PrepareVideoPromptSourceInput,
    ) -> Result<PreparedVideoPromptSource, AppError>;

    async fn begin_video_prompt_workflow(
        &self,
        user_id: i64,
        input: BeginVideoPromptWorkflowInput,
    ) -> Result<a4n_domain::workflow::WorkflowRunSummary, AppError>;

    async fn prepare_video_segment_plan_source(
        &self,
        user_id: i64,
        input: PrepareVideoSegmentPlanSourceInput,
    ) -> Result<PreparedVideoSegmentPlanSource, AppError>;

    async fn list_video_prompt_summaries(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<Vec<ChapterVideoPromptSummary>, AppError>;
}

pub const MAX_VIDEO_LIBRARY_IMAGE_IDS: usize = 32;
pub const MAX_VIDEO_PROMPT_REFERENCE_IMAGE_IDS: usize = 16;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoPromptMaterialSource<'a> {
    pub content: Cow<'a, str>,
    pub summary: Option<Cow<'a, str>>,
    pub analysis: Option<Cow<'a, Value>>,
}

impl VideoPromptMaterialSource<'_> {
    pub fn borrow(&self) -> VideoPromptMaterialSource<'_> {
        VideoPromptMaterialSource {
            content: Cow::Borrowed(&self.content),
            summary: self.summary.as_deref().map(Cow::Borrowed),
            analysis: self.analysis.as_deref().map(Cow::Borrowed),
        }
    }
}
