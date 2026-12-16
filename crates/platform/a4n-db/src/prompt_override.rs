mod cleanup;
mod hydration;
mod identity;
mod revisions;
mod storage;
mod types;
pub use revisions::{ProjectPromptRevisionInput, project_revision_history, save_project_revision};

/// Global definitions and project overrides share a configuration revision boundary.
pub async fn configuration_transaction(
    db: &crate::DbHandle,
    exclusive: bool,
) -> Result<crate::DbTransaction, sea_orm::DbErr> {
    use crate::{ConnectionTrait, DbExecutor};
    let tx = db.executor().begin_db_transaction().await?;
    let query = if exclusive {
        "SELECT pg_advisory_xact_lock(1094071632, 1)"
    } else {
        "SELECT pg_advisory_xact_lock_shared(1094071632, 1)"
    };
    tx.query_one(sea_orm::Statement::from_string(
        sea_orm::DbBackend::Postgres,
        query,
    ))
    .await?;
    Ok(tx)
}

pub use cleanup::{
    delete_project_overrides_for_prompt_names, preflight_project_override_keys_for_retired_cleanup,
};
pub use hydration::{project_override_hydration_plan, project_override_summaries};
pub use identity::{normalize_project_override_identity, validate_project_override_content};
pub use storage::{compare_and_set_project_override, load_project_override_persisted_content};
pub use types::{
    ProjectOverrideHydration, ProjectOverrideIdentity, ProjectPromptOverrideSummary,
    PromptOverrideDbError,
};

#[cfg(test)]
use identity::parse_project_override_key;

#[cfg(test)]
mod tests;
