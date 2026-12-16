//! Wire contracts for the prompt capability.

use std::collections::HashMap;

use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub mod request;

pub use a4n_prompt_value_contract::prompt::{
    PromptDefinition, PromptMessageDefinition, PromptMessageRole, PromptMessageSource,
    PromptRegion, PromptRegionImport, PromptRegionKind, PromptRequestKind, PromptRequestParameters,
};

pub mod rendering {
    use a4n_error::AppError;
    use serde_json::Value;
    use std::collections::HashMap;

    /// Application boundary for rendering a named prompt with project scope.
    #[async_trait::async_trait]
    pub trait PromptRenderer: Send + Sync {
        async fn render_prompt(
            &self,
            template_name: &str,
            variables: &HashMap<String, Value>,
            project_id: Option<i64>,
        ) -> Result<String, AppError>;

        async fn render_prompt_for_call(
            &self,
            call_key: &str,
            template_name: &str,
            variables: &HashMap<String, Value>,
            project_id: Option<i64>,
        ) -> Result<String, AppError>;

        async fn render_request_definition(
            &self,
            _call_key: &str,
            _template_name: &str,
            _variables: &HashMap<String, Value>,
            _project_id: Option<i64>,
        ) -> Result<a4n_prompt_value_contract::prompt::PromptDefinition, AppError>;
    }
}

pub const PROMPT_SERVICE_NAME: &str = "prompt";
pub const PROMPT_SERVICE_ADDR_ENV: &str = "A4N_PROMPT_SERVICE_ADDR";
pub const PROMPT_SERVICE_DEFAULT_ADDR: &str = "127.0.0.1:47641";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptEntry {
    pub name: String,
    pub title: String,
    pub content: String,
    pub description: String,
    pub tags: Vec<String>,
    pub category: String,
    pub dependencies: Vec<String>,
    pub is_modified: bool,
    /// Git commit-ish.
    pub version: String,
    pub modified_at: NaiveDateTime,
    /// Callers supplied by the registry.
    pub used_by: Vec<String>,
    /// Path relative to the prompts root supplied by the registry.
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptCategory {
    pub key: String,
    pub label: String,
    pub order: i32,
    pub description: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptEmptyPayload {}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptRenderPayload {
    pub template_name: String,
    pub variables: HashMap<String, Value>,
    pub definition_override: Option<PromptDefinition>,
    pub resolve_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptRenderResolvedPayload {
    pub definition: PromptDefinition,
    pub variables: HashMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptValidateSourcesPayload {
    pub sources: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptRenderAbPayload {
    pub template_name: String,
    pub variables: HashMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptRenderOutput {
    pub definition: PromptDefinition,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptNamePayload {
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptDescriptionsPayload {
    pub names: Vec<String>,
    pub resolve_imports: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptDescription {
    pub default_definition: PromptDefinition,
    pub assembly_call_keys: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptDescriptionsOutput {
    pub prompts: HashMap<String, PromptDescription>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptUpdatePayload {
    pub name: String,
    pub content: String,
    pub author: String,
    pub expected_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptUpdateManyPayload {
    pub updates: Vec<PromptBatchUpdate>,
    pub author: String,
    pub overwrite: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptBatchUpdate {
    pub name: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptValidatePayload {
    pub template_name: String,
    pub variables: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptValidateOutput {
    pub missing: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptRenderAbOutput {
    pub current: String,
    pub original: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CountOutput {
    pub count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptListOutput {
    pub prompts: Vec<PromptEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptVersionHistoryOutput {
    pub versions: Vec<PromptVersionSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptVersionSummary {
    pub version: String,
    pub timestamp: NaiveDateTime,
    pub author: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptVersionDiffPayload {
    pub name: String,
    pub version_a: String,
    pub version_b: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptVersionDiffOutput {
    pub diff: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_payloads_are_strict_and_route_specific() {
        let unknown = serde_json::from_value::<PromptNamePayload>(
            serde_json::json!({"name": "chapter", "legacy_name": "old"}),
        )
        .expect_err("unknown prompt payload fields must fail");
        assert!(unknown.to_string().contains("unknown field `legacy_name`"));

        serde_json::from_value::<PromptNamePayload>(serde_json::json!({
            "name": "writing",
            "content": "legacy"
        }))
        .expect_err("name payload must reject content");
    }

    #[test]
    fn current_producers_must_send_complete_collections() {
        serde_json::from_value::<PromptValidatePayload>(serde_json::json!({
            "template_name": "writing"
        }))
        .expect_err("validate payload must provide variables");
    }
}
