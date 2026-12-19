use super::model_call::{PreparedVideoModelCall, VideoModelValidator};
use a4n_domain::{
    video_prompt::PreparedVideoPromptGenerationTrace, workflow::ClaimExclusiveWorkflowRunInput,
};
use a4n_error::AppError;
use a4n_video_contract::timeline::VideoInsertedSegmentGenerationOptions;
use serde::{Deserialize, Serialize};

pub const INSERTED_SEGMENT_PROMPT_NAME: &str = "chapter_video_inserted_segment";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GenerateInsertedSegmentInput {
    pub project_id: i64,
    pub chapter_id: i64,
    pub root_project_id: i64,
    pub active_task_id: String,
    pub retry_of_task_id: Option<String>,
    pub options: VideoInsertedSegmentGenerationOptions,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InsertedSegmentGenerationResult {
    pub workflow_run_id: i64,
    pub revision: String,
}

#[async_trait::async_trait]
pub trait InsertedSegmentHost: Send {
    async fn begin(&mut self, input: ClaimExclusiveWorkflowRunInput) -> Result<i64, AppError>;
    async fn model(
        &mut self,
        call: PreparedVideoModelCall,
        validator: &mut dyn VideoModelValidator,
    ) -> Result<PreparedVideoPromptGenerationTrace, AppError>;
}
