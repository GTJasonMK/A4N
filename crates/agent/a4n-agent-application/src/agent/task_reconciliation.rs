use super::AgentApplication;
use a4n_agent_runtime_contract::{
    AgentExternalTaskWaitSnapshot, AgentGenerationCancelSnapshot,
    AgentTaskReconciliationApplicationPort, AgentWorkflowCancelSnapshot,
};
use a4n_error::AppError;

#[async_trait::async_trait]
impl AgentTaskReconciliationApplicationPort for AgentApplication {
    async fn generation_cancel_candidates(
        &self,
        after_task_id: &str,
    ) -> Result<Vec<AgentGenerationCancelSnapshot>, AppError> {
        AgentApplication::generation_cancel_candidates(self, after_task_id).await
    }

    async fn workflow_cancel_candidates(
        &self,
        after_workflow_run_id: i64,
    ) -> Result<Vec<AgentWorkflowCancelSnapshot>, AppError> {
        AgentApplication::workflow_cancel_candidates(self, after_workflow_run_id).await
    }

    async fn external_task_waits(
        &self,
        after_run_id: i64,
    ) -> Result<Vec<AgentExternalTaskWaitSnapshot>, AppError> {
        AgentApplication::external_task_waits(self, after_run_id).await
    }

    async fn wake_external_task_wait(
        &self,
        run_id: i64,
        execution_id: i64,
    ) -> Result<(), AppError> {
        AgentApplication::wake_external_task_wait(self, run_id, execution_id).await
    }
}
