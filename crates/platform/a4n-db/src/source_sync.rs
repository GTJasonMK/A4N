use sea_orm::DbErr;

use crate::project::{
    SOURCE_SYNC_CONFLICT, SOURCE_SYNC_CURRENT, SOURCE_SYNC_DETACHED, SOURCE_SYNC_ROOT_UPDATED,
};

mod candidates;
mod conflicts;
mod decisions;
mod dry_run;
mod galgame;
mod generation_specs;
mod plan;
mod preview;
mod run;
mod snapshots;

pub const RESOLVED_BY_REGENERATE_SCENE_ACTION: &str = "resolved_by_regenerate_scene";

pub use candidates::{
    SourceSyncAnchorConflictCandidateRecord, SourceSyncProfileGenerationSpecRefRecord,
    anchor_conflict_candidates_for_run, generation_specs_for_profile_refs,
    generation_specs_for_source_chapter, generation_specs_for_source_chapters,
    local_states_for_generation_specs,
};
pub use conflicts::{
    SourceSyncConflictRecordInput, SourceSyncDecisionRecordInput, detach_derived_project_record,
    source_sync_conflict_for_decision, source_sync_conflict_records_for_decisions,
    source_sync_conflicts_for_decisions,
};
pub(in crate::source_sync) use conflicts::{
    insert_source_sync_conflict_records, insert_source_sync_decision_record,
    resolve_source_sync_conflict_record,
};
pub use decisions::{
    PreparedSourceSyncDecisionRecordInput, SourceSyncRefreshSpecRecordInput,
    apply_prepared_source_sync_decisions_records_transaction,
};
pub use dry_run::{
    UpdateSourceSyncDryRunSummaryInput, insert_source_sync_dry_run_record,
    update_source_sync_dry_run_summary,
};
use galgame::validate_prepared_galgame_scene_regeneration_record;
pub use galgame::{
    SourceSyncGalgameAnchorConflictCandidateRecord, SourceSyncGalgameAnchorConflictLineRecord,
    SourceSyncGalgameAnchorRecord, SourceSyncGalgameSceneConflictCandidateRecord,
    SourceSyncGalgameSceneConflictSceneRecord, SourceSyncGalgameSceneLineWriteRecordInput,
    SourceSyncGalgameSceneRegenerationApplyRecord, SourceSyncGalgameSceneRegenerationSourceRecord,
    SourceSyncGalgameSceneWriteRecordInput, galgame_scene_regeneration_source_record,
    galgame_scene_regeneration_source_record_from_records,
};
pub(in crate::source_sync) use galgame::{
    apply_galgame_scene_regeneration_record, galgame_anchor_conflict_candidates_for_run,
    galgame_scene_conflict_candidates_for_chapter_changes,
};
pub use generation_specs::{
    SourceSyncAnchorMappingRecord, SourceSyncEntityRefRecordInput,
    SourceSyncManualPromptArtifactRecordInput, SourceSyncMediaRefRecordInput,
    SourceSyncPromptArtifactRecordInput, SourceSyncReplacementSegmentRecordInput,
    SourceSyncReplacementSpecRecordInput, SourceSyncTextAnchorRefRecordInput,
};
use generation_specs::{
    create_source_sync_replacement_spec_record, source_sync_params_with_prompt_kind,
};
pub(in crate::source_sync) use generation_specs::{
    delete_generation_spec_records, delete_local_generation_spec_record,
    generation_spec_for_source_sync_run, insert_generation_spec_ref_records,
    insert_manual_source_sync_prompt_artifact_record, rebind_generation_spec_anchor_records,
    render_and_insert_source_sync_prompt_artifact_record, replace_generation_spec_ref_records,
    source_snapshot_chapter_id_for_source, update_generation_spec_params_record,
    update_generation_spec_to_snapshot_record,
};
pub use plan::SourceSyncPlanRecord;
use plan::source_sync_plan_record;
pub use preview::create_source_sync_preview_records;
pub(in crate::source_sync) use run::finalize_source_sync_apply_run_record;
pub use run::{
    FinalizeSourceSyncApplyRunInput, apply_unconflicted_source_sync_records_transaction,
    load_source_sync_apply_run_domain_record, load_source_sync_apply_run_record,
    source_sync_run_by_id, source_sync_run_record_by_id,
};
pub use snapshots::{
    SourceSnapshotChapterChangeRecord, SourceSnapshotDiffRecord, SourceSnapshotProfileChangeRecord,
    diff_source_snapshots, source_sync_chapter_scope_for_derived_project,
};

const SYNC_RUN_STATUS_PLANNED: &str =
    a4n_domain::source_sync::SourceSyncRunStatus::Planned.as_str();
const SYNC_RUN_MODE_DRY_RUN: &str = a4n_domain::source_sync::SourceSyncRunMode::DryRun.as_str();
const SYNC_RUN_MODE_APPLY: &str = a4n_domain::source_sync::SourceSyncRunMode::Apply.as_str();
const SYNC_RUN_STATUS_APPLYING: &str =
    a4n_domain::source_sync::SourceSyncRunStatus::Applying.as_str();
const SYNC_RUN_STATUS_COMPLETED: &str =
    a4n_domain::source_sync::SourceSyncRunStatus::Completed.as_str();
const CONFLICT_STATUS_PENDING: &str =
    a4n_domain::source_sync::SourceSyncConflictStatus::Pending.as_str();
const CONFLICT_STATUS_RESOLVED: &str =
    a4n_domain::source_sync::SourceSyncConflictStatus::Resolved.as_str();
#[derive(Debug, thiserror::Error)]
pub enum SourceSyncDbError {
    #[error("{0}")]
    InvalidArgument(String),
    #[error("当前状态 {current} 不允许执行 {operation}")]
    InvalidState { current: String, operation: String },
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    Internal(String),
    #[error(transparent)]
    Database(#[from] DbErr),
}

impl From<SourceSyncDbError> for a4n_error::AppError {
    fn from(error: SourceSyncDbError) -> Self {
        match error {
            SourceSyncDbError::InvalidArgument(message) => Self::InvalidArgument(message),
            SourceSyncDbError::InvalidState { current, operation } => {
                Self::InvalidState { current, operation }
            }
            SourceSyncDbError::NotFound(message) => Self::NotFound(message),
            SourceSyncDbError::Forbidden(message) => Self::Forbidden(message),
            SourceSyncDbError::Internal(message) => Self::Internal(anyhow::anyhow!(message)),
            SourceSyncDbError::Database(error) => Self::database(error),
        }
    }
}

pub async fn load_source_sync_apply_workflow(
    db: &impl sea_orm::ConnectionTrait,
    workflow_run_id: i64,
) -> Result<a4n_domain::source_sync::SourceSyncRunRecord, SourceSyncDbError> {
    use a4n_db_models::models::generation::workflow_run;
    use a4n_domain::{
        source_sync::SOURCE_SYNC_APPLY_WORKFLOW_KIND, workflow::WORKFLOW_STATUS_RUNNING,
    };
    use sea_orm::EntityTrait;

    let workflow = workflow_run::Entity::find_by_id(workflow_run_id)
        .one(db)
        .await?
        .ok_or_else(|| {
            SourceSyncDbError::NotFound(format!("源同步工作流不存在: {workflow_run_id}"))
        })?;
    let sync_run_id = workflow
        .scope_id
        .filter(|_| {
            workflow.scope_table.as_deref() == Some("source_sync_run")
                && workflow.workflow_kind == SOURCE_SYNC_APPLY_WORKFLOW_KIND
                && workflow.status == WORKFLOW_STATUS_RUNNING
        })
        .ok_or_else(|| SourceSyncDbError::InvalidState {
            current: "source_sync_apply_workflow_inactive".into(),
            operation: "准备源同步".into(),
        })?;
    let run = load_source_sync_apply_run_domain_record(db, sync_run_id).await?;
    if workflow.project_id != Some(run.derived_project_id)
        || workflow.root_project_id != Some(run.root_project_id)
        || workflow.source_snapshot_id != Some(run.to_snapshot_id)
    {
        return Err(SourceSyncDbError::Forbidden(
            "工作流与本次源同步范围不同".into(),
        ));
    }
    Ok(run)
}

impl From<crate::project::ProjectMutationError> for SourceSyncDbError {
    fn from(error: crate::project::ProjectMutationError) -> Self {
        use crate::project::ProjectMutationError;
        match error {
            ProjectMutationError::InvalidArgument(message) => Self::InvalidArgument(message),
            ProjectMutationError::NotFound(message) => Self::NotFound(message),
            ProjectMutationError::Forbidden(message) => Self::Forbidden(message),
            ProjectMutationError::Internal(message) => Self::Internal(message),
            ProjectMutationError::Database(error) => Self::Database(error),
        }
    }
}

fn required_text<'a>(value: &'a str, label: &str) -> Result<&'a str, SourceSyncDbError> {
    let value = value.trim();
    if value.is_empty() {
        Err(SourceSyncDbError::InvalidArgument(format!(
            "{label} 不能为空"
        )))
    } else {
        Ok(value)
    }
}

fn required_owned_text(value: String, label: &str) -> Result<String, SourceSyncDbError> {
    Ok(required_text(&value, label)?.to_string())
}

fn source_sync_generation_db_error(err: crate::generation::GenerationDbError) -> SourceSyncDbError {
    match err {
        crate::generation::GenerationDbError::InvalidArgument(message) => {
            SourceSyncDbError::InvalidArgument(message)
        }
        crate::generation::GenerationDbError::NotFound(message) => {
            SourceSyncDbError::NotFound(message)
        }
        crate::generation::GenerationDbError::Database(err) => SourceSyncDbError::Database(err),
    }
}

fn validate_positive_id(value: i64, label: &str) -> Result<(), SourceSyncDbError> {
    if value > 0 {
        Ok(())
    } else {
        Err(SourceSyncDbError::InvalidArgument(format!(
            "{label} 必须为正数"
        )))
    }
}
