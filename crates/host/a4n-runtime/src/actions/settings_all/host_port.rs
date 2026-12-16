use std::collections::HashMap;

use a4n_api_contract::config::{PromptRow, SettingsAllHostPort};
use a4n_api_contract::package::PackageId;
use a4n_error::AppError;
use async_trait::async_trait;

use crate::{
    AppState,
    actions::prompt_records::{
        prompt_context, prompt_get_runtime_entry, prompt_list_runtime_entries,
        prompt_update_many_runtime,
    },
};

pub(super) struct RuntimeSettingsAllHostPort<'a> {
    pub(super) state: &'a AppState,
}

#[async_trait]
impl SettingsAllHostPort for RuntimeSettingsAllHostPort<'_> {
    async fn modified_prompts(&self) -> Result<Vec<PromptRow>, AppError> {
        if self.state.runtime_profile().uses_sidecars()
            && !self
                .state
                .package_read_application()
                .execution_enabled(PackageId::AiWorkflow)
                .await?
        {
            return Ok(Vec::new());
        }
        Ok(prompt_list_runtime_entries(self.state)
            .await
            .map_err(|error| {
                AppError::Internal(anyhow::anyhow!("读取提示词运行时状态失败：{error}"))
            })?
            .into_iter()
            .filter(|prompt| prompt.is_modified)
            .map(|prompt| PromptRow {
                name: prompt.name,
                content: prompt.content,
            })
            .collect())
    }

    async fn prepare_prompt_import(
        &self,
        rows: &[PromptRow],
    ) -> Result<Vec<(String, String)>, AppError> {
        let mut sources = HashMap::with_capacity(rows.len());
        let mut snapshots = Vec::with_capacity(rows.len());
        for row in rows {
            sources.insert(row.name.clone(), row.content.clone());
            let entry = prompt_get_runtime_entry(self.state, &row.name)
                .await
                .map_err(AppError::InvalidArgument)?;
            snapshots.push((row.name.clone(), entry.content));
        }
        self.state
            .prompt_mutation_application()
            .validate_runtime_sources(&prompt_context(), sources)
            .await?;
        Ok(snapshots)
    }

    async fn import_prompts(
        &self,
        rows: Vec<PromptRow>,
        overwrite: bool,
    ) -> Result<Vec<String>, AppError> {
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let updates = rows
            .into_iter()
            .map(|row| (row.name, row.content))
            .collect();
        let imported =
            prompt_update_many_runtime(self.state, updates, "settings_import", overwrite)
                .await
                .map_err(|error| {
                    AppError::InvalidArgument(format!("提示词批量导入失败：{error}"))
                })?;
        Ok(imported.into_iter().map(|entry| entry.name).collect())
    }

    async fn rollback_prompts(&self, snapshots: Vec<(String, String)>) -> Result<(), AppError> {
        if snapshots.is_empty() {
            return Ok(());
        }
        prompt_update_many_runtime(self.state, snapshots, "settings_import_rollback", true)
            .await
            .map(|_| ())
            .map_err(|error| AppError::InvalidArgument(error.to_string()))
    }
}
