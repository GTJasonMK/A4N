use super::contracts::SourceSyncDecisionInput;
use super::decisions::prepare_decision_execution_context;
use super::preparation::prepared_source_sync_decisions;
use super::rules::source_sync_decisions_require_galgame_preparation;
use crate::OrchestratorContext;
use crate::source_sync::source_sync_db_error;
use a4n_db::source_sync::SourceSyncPlanRecord;
use a4n_domain::source_sync::SourceSyncRunRecord;
use a4n_error::AppError;
use a4n_galgame_host_contract::pipeline::GalgameSourceSyncPreparationPort;

pub(super) struct ApplySourceSyncApplicationInput<'a> {
    pub user_id: i64,
    pub run: SourceSyncRunRecord,
    pub decisions: Vec<SourceSyncDecisionInput>,
    pub prompt_renderer: &'a dyn a4n_prompt::rendering::PromptRenderer,
    pub galgame: &'a dyn GalgameSourceSyncPreparationPort,
}

impl OrchestratorContext {
    pub(super) async fn run_source_sync_apply_validated(
        &self,
        input: ApplySourceSyncApplicationInput<'_>,
    ) -> Result<SourceSyncPlanRecord, AppError> {
        let decisions_json = serde_json::to_value(&input.decisions)?;
        let workflow = self
            .begin_source_sync_apply_workflow_validated(
                input.run.id,
                input.run.derived_project_id,
                input.run.root_project_id,
                input.run.from_snapshot_id,
                input.run.to_snapshot_id,
                &decisions_json,
            )
            .await?;
        let result = self.apply_source_sync_decisions(&input, workflow.id).await;
        self.finalize_workflow_result(workflow.id, result, "源同步应用")
            .await
    }

    async fn apply_source_sync_decisions(
        &self,
        input: &ApplySourceSyncApplicationInput<'_>,
        workflow_run_id: i64,
    ) -> Result<SourceSyncPlanRecord, AppError> {
        if input.decisions.is_empty() {
            return a4n_db::source_sync::apply_unconflicted_source_sync_records_transaction(
                self.database.executor(),
                input.run.id,
            )
            .await
            .map_err(source_sync_db_error);
        }
        let prepared_context =
            if source_sync_decisions_require_galgame_preparation(&input.decisions) {
                prepare_decision_execution_context(self, input, workflow_run_id).await?
            } else {
                Default::default()
            };
        let prepared_decisions =
            prepared_source_sync_decisions(&input.decisions, &prepared_context)?;
        a4n_db::source_sync::apply_prepared_source_sync_decisions_records_transaction(
            self.database.executor(),
            input.run.id,
            prepared_decisions,
        )
        .await
        .map_err(source_sync_db_error)
    }
}
