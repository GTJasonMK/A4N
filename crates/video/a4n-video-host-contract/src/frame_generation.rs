use std::{borrow::Cow, ops::RangeInclusive};

use a4n_domain::video_prompt::{
    PROMPT_TYPE_FIRST_FRAME, PROMPT_TYPE_FRAME, PROMPT_TYPE_STORYBOARD,
    PreparedVideoPromptGenerationTrace, WORKFLOW_MODE_BOUNDARY_FRAMES,
    WORKFLOW_MODE_FIRST_FRAME_CHAIN, WORKFLOW_MODE_STORYBOARD,
};
use a4n_error::AppError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::preparation::{PreparedVideoPromptMaterials, VideoPromptMaterialSource};
use super::prompt_context::PreparedVideoPromptContext;
use super::prompt_output::VideoFramePrompt;

pub const VIDEO_FRAME_PROMPT_WORKFLOW_KIND: &str = "video_frame_prompts";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FramePromptKind {
    FirstFrame,
    Storyboard,
    Boundary,
}

impl FramePromptKind {
    pub const fn workflow_mode(self) -> &'static str {
        match self {
            Self::FirstFrame => WORKFLOW_MODE_FIRST_FRAME_CHAIN,
            Self::Storyboard => WORKFLOW_MODE_STORYBOARD,
            Self::Boundary => WORKFLOW_MODE_BOUNDARY_FRAMES,
        }
    }

    pub const fn prompt_type(self) -> &'static str {
        match self {
            Self::FirstFrame => PROMPT_TYPE_FIRST_FRAME,
            Self::Storyboard => PROMPT_TYPE_STORYBOARD,
            Self::Boundary => PROMPT_TYPE_FRAME,
        }
    }

    pub const fn prompt_name(self) -> &'static str {
        match self {
            Self::FirstFrame => "chapter_video_first_frame_prompts",
            Self::Storyboard => "chapter_video_storyboard_prompts",
            Self::Boundary => "chapter_video_frame_prompts",
        }
    }

    pub fn frame_numbers(self, target_segment: i32) -> RangeInclusive<i32> {
        match self {
            Self::FirstFrame => 1..=1,
            Self::Storyboard => target_segment..=target_segment,
            Self::Boundary => 1..=2,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GenerateFramePromptInput<'a> {
    pub project_id: i64,
    pub chapter_id: i64,
    pub workflow_run_id: i64,
    pub source: VideoPromptMaterialSource<'a>,
    pub kind: FramePromptKind,
    pub target_segment_number: i32,
    pub reference_image_ids: Cow<'a, [i64]>,
    pub video_library_image_ids: Cow<'a, [i64]>,
    pub style: Cow<'a, str>,
    pub prompt_output_language: Cow<'a, str>,
    pub aspect_ratio: Cow<'a, str>,
    pub source_metadata: Cow<'a, Value>,
    pub rendered_rules: String,
    pub regenerate_existing: bool,
    pub prompt_batch_size: i32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FramePromptModelOutput {
    pub frame: VideoFramePrompt,
    pub trace: PreparedVideoPromptGenerationTrace,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FramePromptModelRequest<'a> {
    pub frame_number: i32,
    pub segment_number: i32,
    pub duration_secs: i32,
    pub aspect_ratio: Cow<'a, str>,
    pub source_span_ids: Cow<'a, [String]>,
    pub previous_frame_image_id: Option<i64>,
    pub context: PreparedVideoPromptContext,
    pub message: Cow<'a, str>,
}

pub fn frame_reference_image_ids(
    materials: &[i64],
    previous_frame_image_id: Option<i64>,
) -> Vec<i64> {
    previous_frame_image_id
        .into_iter()
        .chain(
            materials
                .iter()
                .copied()
                .filter(|id| Some(*id) != previous_frame_image_id),
        )
        .collect()
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FramePromptProgress {
    Progress { current: u32, message: String },
    Committed { frame_number: i32, message: String },
}

#[async_trait::async_trait]
pub trait FramePromptHost: Send {
    async fn model(
        &mut self,
        request: FramePromptModelRequest<'_>,
        materials: &PreparedVideoPromptMaterials,
    ) -> Result<FramePromptModelOutput, AppError>;

    async fn progress(&mut self, update: FramePromptProgress) -> Result<(), AppError>;
}
