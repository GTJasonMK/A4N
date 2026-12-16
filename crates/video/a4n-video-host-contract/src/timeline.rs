use a4n_llm_context::LlmContextManifest;
use a4n_video_contract::VideoSegmentWorkflowModeV1;
use a4n_video_contract::timeline::VideoInsertedSegmentGenerationOptions;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepareInsertedSegmentDraftInput {
    pub project_id: i64,
    pub chapter_id: i64,
    pub options: VideoInsertedSegmentGenerationOptions,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedInsertedSegmentDraft {
    pub business_key: String,
    pub workflow_mode: VideoSegmentWorkflowModeV1,
    pub timeline_id: i64,
    pub input_fingerprint: Value,
    pub context: LlmContextManifest,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidateInsertedSegmentOutputInput {
    pub project_id: i64,
    pub workflow_run_id: i64,
    pub task_id: String,
    pub output: String,
}
