use std::borrow::Cow;

use a4n_domain::{
    chapter_visual_plan::VisualSegmentProjectionV3,
    video_prompt::{
        ChapterVideoPromptRecord, ChapterVideoPromptSyncDraft, ChapterVideoPromptSyncPolicy,
    },
};
use a4n_error::AppError;
pub use a4n_video_contract::VideoSegmentPlanV2;
use a4n_video_contract::chapter_generation::ProviderGenerationWorkflow;
use a4n_video_contract::{VideoExecutionShotV3, VideoReferenceMediaRecipeV1};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::VideoProviderValidationMode;
use super::final_prompt::{FinalVideoPromptHost, GenerateFinalVideoPromptInput};
use super::frame_generation::{FramePromptHost, GenerateFramePromptInput};
use super::prompt_context::{PrepareVideoPromptContextInput, PreparedVideoPromptContext};
use super::prompt_output::ValidateVideoPromptOutputInput;
use super::segment_plan::{GenerateVideoSegmentPlanInput, SegmentPlanHost};
use super::timeline::{
    PrepareInsertedSegmentDraftInput, PreparedInsertedSegmentDraft,
    ValidateInsertedSegmentOutputInput,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepareAssemblyInsertInput {
    pub project_id: i64,
    pub chapter_id: i64,
    pub workflow_mode: String,
    pub insert_after_video_id: Option<i64>,
    pub metadata: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedAssemblyInsert {
    pub workflow_mode: String,
    pub metadata: Value,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidateVideoSegmentPlanInput<'a> {
    pub project_id: i64,
    pub validation: VideoSegmentPlanValidation<'a>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum VideoSegmentPlanValidation<'a> {
    Shot {
        shot: VideoSegmentPlanShot<'a>,
        source_span_ids: Vec<String>,
        source: VideoSegmentPlanShotSource<'a>,
    },
    Stored {
        segments: Vec<VideoSegmentPlanV2>,
        source_span_ids: Vec<String>,
        expected_aspect_ratio: Cow<'a, str>,
    },
    Edit {
        segments: Vec<VideoSegmentPlanV2>,
    },
    AgainstShots {
        segments: Vec<VideoSegmentPlanV2>,
        shots: Vec<VideoSegmentPlanShot<'a>>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum VideoSegmentPlanShotSource<'a> {
    Generated { output: Cow<'a, str> },
    Published { segments: Vec<VideoSegmentPlanV2> },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoSegmentPlanShot<'a> {
    pub source_shot_id: Cow<'a, str>,
    pub director_constraints: Cow<'a, VisualSegmentProjectionV3>,
    pub participants: Cow<'a, [String]>,
    pub source_span_ids: Cow<'a, [String]>,
    pub action_beats: Vec<VideoSegmentPlanBeat<'a>>,
}

impl<'a> From<&'a VideoExecutionShotV3> for VideoSegmentPlanShot<'a> {
    fn from(shot: &'a VideoExecutionShotV3) -> Self {
        Self {
            source_shot_id: Cow::Borrowed(&shot.source_shot_id),
            director_constraints: Cow::Borrowed(&shot.director_constraints),
            participants: Cow::Borrowed(&shot.participants),
            source_span_ids: Cow::Borrowed(&shot.source_span_ids),
            action_beats: shot
                .action_beats
                .iter()
                .map(|beat| VideoSegmentPlanBeat {
                    beat_id: Cow::Borrowed(&beat.beat_id),
                    source_span_ids: Cow::Borrowed(&beat.source_span_ids),
                    required: beat.required,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoSegmentPlanBeat<'a> {
    pub beat_id: Cow<'a, str>,
    pub source_span_ids: Cow<'a, [String]>,
    pub required: bool,
}

#[async_trait::async_trait]
pub trait VideoPreparationPort: Send + Sync {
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

    async fn prepare_prompt_materials(
        &self,
        user_id: i64,
        input: PrepareVideoPromptMaterialsInput<'_>,
    ) -> Result<PreparedVideoPromptMaterials, AppError>;

    async fn publish_chapter_prompts(
        &self,
        user_id: i64,
        input: PublishChapterVideoPromptsInput,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError>;

    async fn generate_video_segment_plan(
        &self,
        user_id: i64,
        input: GenerateVideoSegmentPlanInput<'_>,
        host: &mut dyn SegmentPlanHost,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError>;

    async fn prepare_prompt_context(
        &self,
        input: PrepareVideoPromptContextInput<'_>,
    ) -> Result<PreparedVideoPromptContext, AppError>;

    async fn validate_video_segment_plan(
        &self,
        input: ValidateVideoSegmentPlanInput<'_>,
    ) -> Result<Vec<VideoSegmentPlanV2>, AppError>;

    async fn validate_video_prompt_output(
        &self,
        input: ValidateVideoPromptOutputInput<'_>,
    ) -> Result<Value, AppError>;

    async fn prepare_assembly_insert(
        &self,
        user_id: i64,
        input: PrepareAssemblyInsertInput,
    ) -> Result<PreparedAssemblyInsert, AppError>;

    async fn prepare_inserted_segment_draft(
        &self,
        user_id: i64,
        input: PrepareInsertedSegmentDraftInput,
    ) -> Result<PreparedInsertedSegmentDraft, AppError>;

    async fn validate_inserted_segment_output(
        &self,
        user_id: i64,
        input: ValidateInsertedSegmentOutputInput,
    ) -> Result<Value, AppError>;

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
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishChapterVideoPromptsInput {
    pub project_id: i64,
    pub chapter_id: i64,
    pub drafts: Vec<ChapterVideoPromptSyncDraft>,
    pub policy: ChapterVideoPromptSyncPolicy,
}

pub const MAX_VIDEO_LIBRARY_IMAGE_IDS: usize = 32;
pub const MAX_VIDEO_PROMPT_REFERENCE_IMAGE_IDS: usize = 16;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepareVideoPromptMaterialsInput<'a> {
    pub project_id: i64,
    pub chapter_id: i64,
    pub source: VideoPromptMaterialSource<'a>,
    pub reference_image_ids: Cow<'a, [i64]>,
    pub video_library_image_ids: Cow<'a, [i64]>,
    pub scope: VideoPromptMaterialScope,
}

#[derive(Debug, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum VideoPromptMaterialScope {
    Chapter { include_project_context: bool },
    UpdatedReferences,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedVideoPromptMaterials {
    pub chapter_number: i32,
    pub project_context: Option<Value>,
    pub available_assets: Value,
}
