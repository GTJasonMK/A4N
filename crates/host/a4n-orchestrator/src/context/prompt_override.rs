//! 提示词项目覆盖领域私有 owner。
//!
//! 持有 `DbHandle`，封装项目级 prompt override 的读写与清理。

use std::collections::HashSet;

use a4n_db::DbHandle;
use a4n_db::prompt_override::{ProjectPromptOverrideSummary, PromptOverrideDbError};
use a4n_error::AppError;

use super::OrchestratorContext;

#[derive(Clone)]
pub(super) struct PromptOverrideApplication {
    database: DbHandle,
}

impl PromptOverrideApplication {
    pub(super) fn new(database: DbHandle) -> Self {
        Self { database }
    }

    fn connection(&self) -> &impl a4n_db::DbExecutor {
        self.database.executor()
    }

    async fn delete_project_overrides_for_prompt_names(
        &self,
        prompt_names: &HashSet<String>,
    ) -> Result<u64, AppError> {
        a4n_db::prompt_override::delete_project_overrides_for_prompt_names(
            self.connection(),
            prompt_names,
        )
        .await
        .map_err(prompt_override_db_error)
    }

    async fn preflight_project_override_keys_for_retired_cleanup(&self) -> Result<(), AppError> {
        a4n_db::prompt_override::preflight_project_override_keys_for_retired_cleanup(
            self.connection(),
        )
        .await
        .map_err(prompt_override_db_error)
    }

    async fn project_override_summaries(
        &self,
        project_id: i64,
        active_prompt_names: &HashSet<String>,
    ) -> Result<Vec<ProjectPromptOverrideSummary>, AppError> {
        a4n_db::prompt_override::project_override_summaries(
            self.connection(),
            project_id,
            active_prompt_names,
        )
        .await
        .map_err(prompt_override_db_error)
    }
}

fn prompt_override_db_error(error: PromptOverrideDbError) -> AppError {
    match error {
        PromptOverrideDbError::InvalidArgument(message) => AppError::InvalidArgument(message),
        PromptOverrideDbError::NotFound(message) => AppError::NotFound(message),
        PromptOverrideDbError::Project { source } => {
            crate::project::project_mutation_error_to_app_error(source)
        }
        PromptOverrideDbError::Database { source, .. } => AppError::database(source),
    }
}

impl OrchestratorContext {
    pub(crate) async fn delete_project_overrides_for_prompt_names(
        &self,
        prompt_names: &HashSet<String>,
    ) -> Result<u64, AppError> {
        self.prompt_override
            .delete_project_overrides_for_prompt_names(prompt_names)
            .await
    }

    pub(crate) async fn preflight_project_override_keys_for_retired_cleanup(
        &self,
    ) -> Result<(), AppError> {
        self.prompt_override
            .preflight_project_override_keys_for_retired_cleanup()
            .await
    }

    pub(crate) async fn project_override_summaries(
        &self,
        project_id: i64,
        active_prompt_names: &HashSet<String>,
    ) -> Result<Vec<ProjectPromptOverrideSummary>, AppError> {
        self.prompt_override
            .project_override_summaries(project_id, active_prompt_names)
            .await
    }
}
