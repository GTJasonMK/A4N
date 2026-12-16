use std::collections::{HashMap, HashSet};

use a4n_error::AppError;

use crate::engine::{PromptCategory, PromptEntry, PromptVersion};

use super::state::TeraPromptEngine;
use super::variables::missing_template_variables;

impl TeraPromptEngine {
    pub fn render(
        &self,
        template_name: &str,
        variables: &HashMap<String, serde_json::Value>,
        project_id: Option<i64>,
    ) -> Result<String, AppError> {
        let definition = self.render_request_definition(template_name, variables, project_id)?;
        Ok(a4n_prompt::definition::template_source(&definition))
    }

    pub fn get(&self, name: &str) -> Result<PromptEntry, AppError> {
        self.entries
            .read()
            .get(name)
            .cloned()
            .ok_or_else(|| Self::prompt_not_found(name))
    }

    pub fn list_all(&self) -> Vec<PromptEntry> {
        let mut entries = self.entries.read().values().cloned().collect::<Vec<_>>();
        entries.sort_by(|left, right| left.name.cmp(&right.name));
        entries
    }

    pub fn version_history(&self, name: &str) -> Result<Vec<PromptVersion>, AppError> {
        let entries = self.entries.read();
        let entry = entries
            .get(name)
            .ok_or_else(|| Self::prompt_not_found(name))?;
        let mut history = self
            .version_log
            .read()
            .get(name)
            .cloned()
            .unwrap_or_default();
        history.push(PromptVersion {
            version: entry.version.clone(),
            timestamp: entry.modified_at,
            author: "current".into(),
            message: if entry.is_modified {
                "当前修改版本".into()
            } else {
                "原始版本".into()
            },
            content_snapshot: entry.content.clone(),
        });
        history.reverse();
        Ok(history)
    }

    pub fn diff(&self, name: &str, version_a: &str, version_b: &str) -> Result<String, AppError> {
        let entries = self.entries.read();
        let current = entries
            .get(name)
            .ok_or_else(|| Self::prompt_not_found(name))?;
        let content_for = |version: &str| {
            if current.version == version {
                Ok(current.content.clone())
            } else {
                self.version_log
                    .read()
                    .get(name)
                    .and_then(|history| history.iter().find(|item| item.version == version))
                    .map(|item| item.content_snapshot.clone())
                    .ok_or_else(|| AppError::NotFound(format!("版本 {version} 不存在")))
            }
        };
        let content_a = content_for(version_a)?;
        let content_b = content_for(version_b)?;
        Ok(similar::TextDiff::from_lines(&content_a, &content_b)
            .unified_diff()
            .header(
                &format!("{}[{}]", name, version_a),
                &format!("{}[{}]", name, version_b),
            )
            .to_string())
    }

    pub fn validate_variables(
        &self,
        template_name: &str,
        variables: &HashSet<String>,
    ) -> Result<Vec<String>, AppError> {
        let content = self.definition_source(template_name, None)?;
        missing_template_variables(&content, variables)
            .map_err(|error| AppError::Internal(anyhow::anyhow!("模板变量解析失败: {error}")))
    }

    pub fn categories(&self) -> Result<Vec<PromptCategory>, AppError> {
        let registry = self.registry.read();
        let mut categories = Vec::with_capacity(registry.categories().len());
        for (key, value) in registry.categories() {
            categories.push(PromptCategory {
                key: key.clone(),
                label: value.label.clone(),
                order: value.order,
                description: value.description.clone(),
            });
        }
        categories.sort_by_key(|category| (category.order, category.key.clone()));
        Ok(categories)
    }

    pub fn render_ab(
        &self,
        template_name: &str,
        variables: &HashMap<String, serde_json::Value>,
        project_id: Option<i64>,
    ) -> Result<(String, String), AppError> {
        let current = self.render(template_name, variables, project_id)?;
        let definition = self.resolved_default_definition(template_name)?;
        let rendered = crate::tera_engine::render_definition(&definition, variables)
            .map_err(AppError::InvalidArgument)?;
        let original = a4n_prompt::definition::template_source(&rendered);
        Ok((current, original))
    }
}
