use std::borrow::Cow;

use a4n_domain::video_prompt::PreparedVideoPromptGenerationTrace;
use a4n_error::AppError;
use a4n_video_contract::{VideoSegmentExecutionRecipeV1, VideoSegmentPlanV2};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::preparation::VideoPromptMaterialSource;
use super::prompt_context::PreparedVideoPromptContext;
use super::prompt_output::GeneratedVideoPromptShot;

pub const VIDEO_FINAL_PROMPT_WORKFLOW_KIND: &str = "video_prompts";

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GenerateFinalVideoPromptInput<'a> {
    pub project_id: i64,
    pub chapter_id: i64,
    pub workflow_run_id: i64,
    pub segment_plan_prompt_id: i64,
    pub source: VideoPromptMaterialSource<'a>,
    pub source_metadata: Cow<'a, Value>,
    pub recipe: Cow<'a, VideoSegmentExecutionRecipeV1>,
    pub rendered_rules: String,
    pub regenerate_existing: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinalVideoPromptModelRequest<'a> {
    pub context: PreparedVideoPromptContext,
    pub chapter_number: i32,
    pub segment: Cow<'a, VideoSegmentPlanV2>,
    pub available_assets: Cow<'a, Value>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinalVideoPromptModelOutput {
    pub prompt: GeneratedVideoPromptShot,
    pub trace: PreparedVideoPromptGenerationTrace,
}

#[async_trait::async_trait]
pub trait FinalVideoPromptHost: Send {
    async fn model(
        &mut self,
        request: FinalVideoPromptModelRequest<'_>,
    ) -> Result<FinalVideoPromptModelOutput, AppError>;
}
