use crate::WorkerState;
use a4n_db::{
    TransactionTrait,
    workflow::{self, WorkflowProgressEventInput},
};
use a4n_error::AppError;

impl WorkerState {
    pub(in crate::manga) async fn record_manga_pipeline_progress_with_total(
        &self,
        workflow_run_id: i64,
        task_id: &str,
        stage: &str,
        current: i32,
        total: i32,
        message: &str,
    ) -> Result<(), AppError> {
        if current < 0 || total <= 0 || current > total {
            return Err(AppError::InvalidArgument(format!(
                "漫画流水线进度无效: current={current}, total={total}"
            )));
        }
        let tx = self.database.executor().begin().await?;
        let run = workflow::mark_workflow_current_step(&tx, workflow_run_id, stage).await?;
        if run.active_task_id.as_deref() != Some(task_id) {
            return Err(AppError::InvalidState {
                current: "manga_pipeline_task_mismatch".into(),
                operation: "记录漫画流水线进度".into(),
            });
        }
        workflow::record_workflow_progress_event(
            &tx,
            WorkflowProgressEventInput {
                workflow_run_id,
                task_id: Some(task_id),
                current: current as u32,
                total: total as u32,
                message,
                meta: None,
            },
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }
}
