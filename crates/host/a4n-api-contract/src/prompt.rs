use std::collections::HashMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use a4n_domain::content::{
    ContentDocument, ContentDocumentDraft, ContentDocumentRecord, ContentDocumentSummary,
    ContentFieldBinding, ContentSchemaDefinition, ContentSchemaRevision,
};
pub use a4n_domain::json_contract::{CustomOutputContract, OutputProjection};
pub use a4n_domain::prompt::{
    PromptBoundSource, PromptDefinition, PromptMessageDefinition, PromptMessageRole,
    PromptMessageSource, PromptRegion, PromptRegionImport, PromptRegionKind, PromptRequestKind,
    PromptRequestParameters,
};
pub use a4n_prompt_contract::PromptEntry;

pub use a4n_prompt_contract::rendering::PromptRenderer as PromptRenderPort;

/// Runtime-supplied execution context for the prompt owner.
#[derive(Debug, Clone)]
pub struct PromptExecutionContext {
    user_id: Option<i64>,
    runtime_config_snapshot: Option<Value>,
}

pub type PromptContextSource = std::sync::Arc<dyn Fn() -> PromptExecutionContext + Send + Sync>;

impl PromptExecutionContext {
    pub fn new(user_id: Option<i64>, runtime_config_snapshot: Option<Value>) -> Self {
        Self {
            user_id,
            runtime_config_snapshot,
        }
    }

    pub fn user_id(&self) -> Option<i64> {
        self.user_id
    }

    pub fn runtime_config_snapshot(&self) -> Option<&Value> {
        self.runtime_config_snapshot.as_ref()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PromptEntrySummary {
    pub name: String,
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
    pub category: String,
    pub dependencies: Vec<String>,
    pub is_modified: bool,
    pub version: String,
    pub used_by: Vec<String>,
    pub path: String,
    pub definition: PromptDefinition,
    pub default_definition: PromptDefinition,
    pub output_definitions: Vec<PromptOutputDefinition>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PromptVersionSummary {
    pub version: String,
    pub timestamp: String,
    pub author: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AbRenderResult {
    pub current: String,
    pub original: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
#[schemars(extend("required" = ["project_id", "template_name", "variables"]))]
pub struct RenderInput {
    #[schemars(length(min = 1, max = 255))]
    pub template_name: String,
    pub variables: HashMap<String, Value>,
    #[serde(deserialize_with = "crate::serde_update::deserialize_required_nullable_field")]
    #[schemars(range(min = 1))]
    pub project_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct UpdatePromptInput {
    #[schemars(length(min = 1, max = 255))]
    pub name: String,
    pub definition: PromptDefinition,
    #[schemars(length(min = 1, max = 120))]
    pub expected_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ResetPromptInput {
    pub name: String,
    pub expected_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
#[schemars(extend("required" = ["project_id", "output_name"]))]
pub struct PreviewPromptInput {
    pub name: String,
    pub definition: PromptDefinition,
    pub variables: HashMap<String, Value>,
    pub input: String,
    #[serde(deserialize_with = "crate::serde_update::deserialize_required_nullable_field")]
    pub project_id: Option<i64>,
    #[serde(deserialize_with = "crate::serde_update::deserialize_required_nullable_field")]
    pub output_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PromptPreview {
    pub definition: PromptDefinition,
    pub request: Value,
    pub estimated_input_tokens: usize,
    pub output_definitions: Vec<PromptOutputDefinition>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RunPromptTrialInput {
    pub trial_id: String,
    pub preview: PreviewPromptInput,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PromptTrialResult {
    pub trial_id: String,
    pub status: String,
    pub preview: Option<PromptPreview>,
    pub response: Option<String>,
    pub usage: Option<Value>,
    pub validation_error: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ListContentDocumentsInput {
    #[schemars(range(min = 1))]
    pub project_id: i64,
    pub producer: Option<String>,
    pub chapter_id: Option<i64>,
    pub before_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReadContentDocumentInput {
    #[schemars(range(min = 1))]
    pub project_id: i64,
    #[schemars(range(min = 1))]
    pub document_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SaveContentDocumentInput {
    #[schemars(range(min = 1))]
    pub project_id: i64,
    pub document_id: Option<i64>,
    pub expected_revision: Option<i64>,
    pub document: ContentDocumentDraft,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SetOverrideInput {
    #[schemars(range(min = 1))]
    pub project_id: i64,
    #[schemars(length(min = 1, max = 255))]
    pub name: String,
    pub definition: PromptDefinition,
    #[serde(deserialize_with = "crate::serde_update::deserialize_required_nullable_field")]
    pub expected_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RemoveOverrideInput {
    #[schemars(range(min = 1))]
    pub project_id: i64,
    #[schemars(length(min = 1, max = 255))]
    pub name: String,
    #[serde(deserialize_with = "crate::serde_update::deserialize_required_nullable_field")]
    pub expected_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct VersionDiffInput {
    #[schemars(length(min = 1, max = 255))]
    pub name: String,
    #[schemars(length(min = 1, max = 64))]
    pub version_a: String,
    #[schemars(length(min = 1, max = 64))]
    pub version_b: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ValidateVarsInput {
    #[schemars(length(min = 1, max = 255))]
    pub template_name: String,
    pub variables: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CategoryInfo {
    pub key: String,
    pub label: String,
    pub order: i32,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProjectPromptOverrideSummary {
    pub prompt_name: String,
    pub updated_at: String,
    pub definition: PromptDefinition,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProjectPromptHistoryInput {
    pub project_id: i64,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProjectPromptRevisionSummary {
    pub id: i64,
    pub definition: PromptDefinition,
    pub is_override: bool,
    pub author: String,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(tag = "format", rename_all = "snake_case", deny_unknown_fields)]
pub enum PromptOutputDefinition {
    Json { name: String, schema: Value },
    Text { name: String },
    ToolCalls { name: String },
}

impl PromptOutputDefinition {
    pub fn name(&self) -> &str {
        match self {
            Self::Json { name, .. } | Self::Text { name } | Self::ToolCalls { name } => name,
        }
    }

    pub fn schema(&self) -> Option<&Value> {
        match self {
            Self::Json { schema, .. } => Some(schema),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PromptNameArgs {
    #[schemars(length(min = 1, max = 255))]
    pub name: String,
}

/// Prompt record read boundary owned by the prompt application.
#[async_trait::async_trait]
pub trait PromptReadApplicationPort: Send + Sync {
    async fn project_history(
        &self,
        user_id: i64,
        input: ProjectPromptHistoryInput,
    ) -> Result<Vec<ProjectPromptRevisionSummary>, a4n_error::AppError>;
    async fn content_documents(
        &self,
        user_id: i64,
        input: ListContentDocumentsInput,
    ) -> Result<Vec<ContentDocumentSummary>, a4n_error::AppError>;

    async fn content_document(
        &self,
        user_id: i64,
        input: ReadContentDocumentInput,
    ) -> Result<ContentDocumentRecord, a4n_error::AppError>;
    async fn trial_history(
        &self,
        user_id: i64,
        name: &str,
    ) -> Result<Vec<PromptTrialResult>, a4n_error::AppError>;

    async fn preview_request(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: PreviewPromptInput,
    ) -> Result<PromptPreview, a4n_error::AppError>;

    async fn render_request_definition(
        &self,
        context: &PromptExecutionContext,
        call_key: &str,
        template_name: &str,
        variables: HashMap<String, Value>,
        project_id: Option<i64>,
    ) -> Result<PromptDefinition, a4n_error::AppError>;

    async fn render_template(
        &self,
        context: &PromptExecutionContext,
        template_name: &str,
        variables: HashMap<String, Value>,
        project_id: Option<i64>,
    ) -> Result<String, a4n_error::AppError>;

    async fn list_records(
        &self,
        context: &PromptExecutionContext,
    ) -> Result<Vec<PromptEntrySummary>, a4n_error::AppError>;

    async fn version_history(
        &self,
        context: &PromptExecutionContext,
        name: &str,
    ) -> Result<Vec<PromptVersionSummary>, a4n_error::AppError>;

    async fn render_record(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: RenderInput,
    ) -> Result<String, a4n_error::AppError>;

    async fn render_template_for_call(
        &self,
        context: &PromptExecutionContext,
        call_key: &str,
        template_name: &str,
        variables: HashMap<String, Value>,
        project_id: Option<i64>,
    ) -> Result<String, a4n_error::AppError>;

    async fn render_ab(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: RenderInput,
    ) -> Result<AbRenderResult, a4n_error::AppError>;

    async fn list_project_overrides(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        project_id: i64,
    ) -> Result<Vec<ProjectPromptOverrideSummary>, a4n_error::AppError>;

    async fn version_diff(
        &self,
        context: &PromptExecutionContext,
        input: VersionDiffInput,
    ) -> Result<String, a4n_error::AppError>;

    async fn validate_variables(
        &self,
        context: &PromptExecutionContext,
        input: ValidateVarsInput,
    ) -> Result<Vec<String>, a4n_error::AppError>;

    async fn list_categories(
        &self,
        context: &PromptExecutionContext,
    ) -> Result<Vec<CategoryInfo>, a4n_error::AppError>;

    async fn runtime_entry(
        &self,
        context: &PromptExecutionContext,
        name: &str,
    ) -> Result<PromptEntry, a4n_error::AppError>;

    async fn runtime_entries(
        &self,
        context: &PromptExecutionContext,
    ) -> Result<Vec<PromptEntry>, a4n_error::AppError>;
}

/// Prompt record mutation boundary owned by the prompt application.
#[async_trait::async_trait]
pub trait PromptMutationApplicationPort: Send + Sync {
    async fn recover_interrupted_trials(&self) -> Result<(), a4n_error::AppError>;
    async fn save_content_document(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: SaveContentDocumentInput,
    ) -> Result<ContentDocumentRecord, a4n_error::AppError>;
    async fn run_trial(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: RunPromptTrialInput,
    ) -> Result<PromptTrialResult, a4n_error::AppError>;

    async fn load_defaults(
        &self,
        context: &PromptExecutionContext,
    ) -> Result<usize, a4n_error::AppError>;

    async fn update_record(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: UpdatePromptInput,
    ) -> Result<PromptEntrySummary, a4n_error::AppError>;

    async fn reset_record(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: ResetPromptInput,
    ) -> Result<PromptEntrySummary, a4n_error::AppError>;

    async fn set_project_override(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: SetOverrideInput,
    ) -> Result<(), a4n_error::AppError>;

    async fn remove_project_override(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: RemoveOverrideInput,
    ) -> Result<(), a4n_error::AppError>;

    async fn validate_runtime_sources(
        &self,
        context: &PromptExecutionContext,
        sources: HashMap<String, String>,
    ) -> Result<(), a4n_error::AppError>;

    async fn update_many_runtime(
        &self,
        context: &PromptExecutionContext,
        updates: Vec<(String, String)>,
        author: &str,
        overwrite: bool,
    ) -> Result<Vec<PromptEntry>, a4n_error::AppError>;
}

#[cfg(test)]
mod tests {
    use super::{RenderInput, UpdatePromptInput};

    #[test]
    fn render_scope_is_required_even_when_global() {
        serde_json::from_value::<RenderInput>(serde_json::json!({
            "template_name": "writing",
            "variables": {}
        }))
        .expect_err("project_id must be explicit");

        let input = serde_json::from_value::<RenderInput>(serde_json::json!({
            "template_name": "writing",
            "variables": {},
            "project_id": null
        }))
        .unwrap();
        assert_eq!(input.project_id, None);
    }

    #[test]
    fn update_author_is_owned_by_authenticated_host() {
        serde_json::from_value::<UpdatePromptInput>(serde_json::json!({
            "name": "writing",
            "content": "content",
            "author": "client"
        }))
        .expect_err("client author must be rejected");
    }
}
