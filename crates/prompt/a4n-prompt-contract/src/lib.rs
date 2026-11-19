//! Wire contracts for the prompt capability.

use std::collections::HashMap;

use chrono::NaiveDateTime;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
    }
}

pub const PROMPT_SERVICE_NAME: &str = "prompt";
pub const PROMPT_RENDER_CAPABILITY_VERSION: &str = "prompt-render-v9";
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

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PromptAssemblyConfig {
    pub blocks: Vec<PromptAssemblyBlock>,
    #[serde(default)]
    pub output_contract: Option<a4n_domain::json_contract::CustomOutputContract>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PromptAssemblyBlock {
    pub id: String,
    #[serde(default)]
    pub title: String,
    pub kind: PromptAssemblyBlockKind,
    pub value: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PromptAssemblyBlockKind {
    Template,
    Variable,
    Custom,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PromptAssemblySource {
    SystemDefault,
    Global,
    Project,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PromptAssemblySnapshot {
    pub call_key: String,
    pub prompt_name: String,
    pub config: PromptAssemblyConfig,
    pub source: PromptAssemblySource,
}

impl PromptAssemblyConfig {
    pub fn system_default(prompt_name: impl Into<String>) -> Self {
        Self {
            output_contract: None,
            blocks: vec![PromptAssemblyBlock {
                id: "primary".into(),
                title: String::new(),
                kind: PromptAssemblyBlockKind::Template,
                value: prompt_name.into(),
                enabled: true,
            }],
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if let Some(contract) = &self.output_contract {
            contract.validate()?;
        }
        if self.blocks.is_empty() || self.blocks.len() > 64 {
            return Err("提示词装配必须包含 1 到 64 个模块".into());
        }
        let mut ids = std::collections::HashSet::new();
        let mut enabled = false;
        for block in &self.blocks {
            if block.title.chars().count() > 120 || block.title.chars().any(char::is_control) {
                return Err("分区名称不能超过 120 个字或包含换行等控制字符".into());
            }
            if block.id.trim().is_empty() || block.id.chars().any(char::is_control) {
                return Err("提示词装配模块 ID 不能为空或包含控制字符".into());
            }
            if !ids.insert(block.id.as_str()) {
                return Err(format!("提示词装配模块 ID 重复：{}", block.id));
            }
            if block.enabled && block.value.trim().is_empty() {
                return Err(format!("提示词装配模块 {} 内容不能为空", block.id));
            }
            if block.value.len() > 100_000 {
                return Err(format!("提示词装配模块 {} 超过长度限制", block.id));
            }
            enabled |= block.enabled;
        }
        if !enabled {
            return Err("提示词装配至少需要启用一个模块".into());
        }
        Ok(())
    }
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
    pub assembly: PromptAssemblySnapshot,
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
    pub rendered: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptNamePayload {
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptUpdatePayload {
    pub name: String,
    pub content: String,
    pub author: String,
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
pub struct PromptSetProjectOverridePayload {
    pub name: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptHydrateOverridesPayload {
    pub overrides: Vec<PromptHydrateOverride>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptHydrateOverride {
    pub name: String,
    pub content: String,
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

        serde_json::from_value::<PromptSetProjectOverridePayload>(serde_json::json!({
            "name": "writing"
        }))
        .expect_err("set payload must require content");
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
        serde_json::from_value::<PromptHydrateOverridesPayload>(serde_json::json!({}))
            .expect_err("hydrate payload must provide overrides");
    }
}
