use std::{borrow::Cow, collections::HashMap};

use a4n_domain::video_prompt::PreparedVideoPromptGenerationTrace;
use a4n_error::AppError;
use a4n_video_contract::VideoSegmentExecutionRecipeV1;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::model_call::{VideoModelCall, VideoModelValidator};
use super::preparation::VideoPromptMaterialSource;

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
    pub variables: Cow<'a, HashMap<String, Value>>,
    pub rendered_rules: String,
    pub regenerate_existing: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinalVideoPromptModelRequest<'a> {
    pub segment_number: i32,
    pub duration_secs: i32,
    pub aspect_ratio: Cow<'a, str>,
    pub call: VideoModelCall,
}

#[async_trait::async_trait]
pub trait FinalVideoPromptHost: Send {
    async fn model(
        &mut self,
        request: FinalVideoPromptModelRequest<'_>,
        validator: &mut dyn VideoModelValidator,
    ) -> Result<PreparedVideoPromptGenerationTrace, AppError>;
}
