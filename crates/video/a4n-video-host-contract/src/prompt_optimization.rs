use a4n_error::AppError;
use a4n_llm_context::LlmContextManifest;
use a4n_llm_provider_contract::provider::UsageInfo;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

pub const OPTIMIZATION_PROMPT_NAME: &str = "chapter_video_prompt_optimization";
pub const OPTIMIZATION_USER_PROMPT_NAME: &str = "chapter_video_prompt_optimization_user";
pub const VIDEO_PROMPT_OPTIMIZATION_ASSEMBLY_CALL_KEY: &str =
    "video_prompts::optimize_chapter_video_prompt";

pub fn video_prompt_optimization_call_key(prompt_id: i64) -> String {
    format!("optimize_chapter_video_prompt:prompt:{prompt_id}")
}

pub fn video_prompt_optimization_output_schema() -> Value {
    a4n_domain::json_contract::typed_output_schema::<OptimizedVideoPromptFields>()
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoPromptOptimizationRequest {
    pub project_id: i64,
    pub payload: String,
    pub context_manifest: LlmContextManifest,
    pub source_fingerprint_sha256: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BeginVideoPromptOptimization {
    pub chapter_id: i64,
    pub mode: String,
    pub input_fingerprint_json: Value,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoPromptOptimizationRun {
    pub workflow_run_id: i64,
    pub input_fingerprint_sha256: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoPromptOptimizationModelOutput {
    pub response_text: String,
    pub usage: Option<UsageInfo>,
    pub finish_reason: Option<String>,
}

#[derive(PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OptimizedVideoPromptFields {
    pub visual_prompt: String,
    #[serde(deserialize_with = "deserialize_required_option")]
    #[schemars(with = "a4n_domain::json_contract::RequiredNullable<String>")]
    pub motion_prompt: Option<String>,
    #[serde(deserialize_with = "deserialize_required_option")]
    #[schemars(with = "a4n_domain::json_contract::RequiredNullable<String>")]
    pub negative_prompt: Option<String>,
}

fn deserialize_required_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

#[async_trait::async_trait]
pub trait VideoPromptOptimizationValidator: Send {
    async fn validate(&mut self, raw: &str) -> Result<(), AppError>;
}

#[async_trait::async_trait]
pub trait VideoPromptOptimizationHost: Send {
    /// Return the audit of the prepared request for the workflow fingerprint.
    async fn prepare(&mut self, input: VideoPromptOptimizationRequest) -> Result<Value, AppError>;

    async fn begin(
        &mut self,
        input: BeginVideoPromptOptimization,
    ) -> Result<VideoPromptOptimizationRun, AppError>;

    async fn model(
        &mut self,
        validator: &mut dyn VideoPromptOptimizationValidator,
    ) -> Result<VideoPromptOptimizationModelOutput, AppError>;
}
