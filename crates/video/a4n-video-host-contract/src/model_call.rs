use std::collections::HashMap;

use a4n_error::AppError;
use a4n_llm_context::LlmContextManifest;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::prompt_context::PreparedVideoPromptContext;

/// The Worker chooses the model input and its checkpoint identity. The Host renders
/// the user template and records the actual template versions before executing it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoModelCall {
    pub prompt_name: String,
    pub variables: HashMap<String, Value>,
    pub context_manifest: LlmContextManifest,
    pub user_context: PreparedVideoPromptContext,
    pub prompt_dependencies: Vec<String>,
    pub fingerprint_extra: Value,
    pub call_key: String,
    pub call_order: i32,
    pub temperature: f32,
    pub checkpoint_context: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedVideoModelCall {
    pub prompt_name: String,
    pub variables: HashMap<String, Value>,
    pub context_manifest: LlmContextManifest,
    pub fingerprint: Value,
    pub call_key: String,
    pub call_order: i32,
    pub temperature: f32,
    pub checkpoint_context: String,
}

#[async_trait::async_trait]
pub trait VideoModelValidator: Send {
    /// Validate the model output and return its canonical checkpoint representation.
    async fn validate(&mut self, raw: &str) -> Result<Value, AppError>;
}

#[async_trait::async_trait]
impl<F> VideoModelValidator for F
where
    F: FnMut(&str) -> Result<Value, AppError> + Send,
{
    async fn validate(&mut self, raw: &str) -> Result<Value, AppError> {
        self(raw)
    }
}
