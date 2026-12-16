//! 漫画导演计划驱动的七阶段生成流水线与漫画提示词账本。

#[cfg(test)]
mod pipeline;
pub(crate) use a4n_manga_core::pipeline::output_schema as prompt_output_schema;
pub(crate) use prompt_optimization::manga_prompt_optimization_output_schema;

use crate::OrchestratorContext;

mod application;
mod prompt_optimization;
mod record_errors;
mod source;

mod workflow;

pub(crate) use a4n_domain::manga::manga_pipeline_business_key;
pub(crate) use a4n_manga_core::pipeline::parse_manga_page_plan;
pub(in crate::manga) use prompt_optimization::MangaPromptOptimizationInput;
pub(crate) use record_errors::manga_prompt_record_error;
pub use source::ensure_manga_source_can_write;
pub(crate) use workflow::manga_pipeline_run_fingerprint;

use crate::workflow::{
    UpsertWorkflowRunInput, WORKFLOW_STATUS_INTERRUPTED, WORKFLOW_STATUS_RUNNING,
};
use a4n_domain::workflow::WorkflowRunSummary;
use a4n_error::AppError;

impl OrchestratorContext {
    pub(crate) async fn ensure_manga_pipeline_not_running(
        &self,
        project_id: i64,
        chapter_id: i64,
        operation: &str,
    ) -> Result<(), AppError> {
        let business_key = manga_pipeline_business_key(project_id, chapter_id);
        if self
            .latest_workflow_run_by_business_key(&business_key)
            .await?
            .is_some_and(|run| run.status == a4n_domain::workflow::WORKFLOW_STATUS_RUNNING)
        {
            return Err(AppError::InvalidState {
                current: "manga_pipeline_running".to_string(),
                operation: format!("{operation}：漫画流水线正在运行"),
            });
        }
        Ok(())
    }

    /// 漫画流水线：校验后创建 workflow_run（RUNNING）。
    pub(crate) async fn begin_manga_pipeline_workflow_validated(
        &self,
        project_id: i64,
        chapter_id: i64,
        input_fingerprint: serde_json::Value,
        task_id: String,
        resume_from_checkpoint: bool,
    ) -> Result<(WorkflowRunSummary, bool), AppError> {
        if project_id <= 0 {
            return Err(AppError::InvalidArgument("项目 ID 必须大于 0".to_string()));
        }
        if chapter_id <= 0 {
            return Err(AppError::InvalidArgument("章节 ID 必须大于 0".to_string()));
        }
        if resume_from_checkpoint {
            let run = a4n_db::manga::resumable_manga_workflow(
                self.database.executor(),
                project_id,
                chapter_id,
                &input_fingerprint,
            )
            .await?;
            return self
                .resume_workflow_run_with_active_task_validated(run.id, &task_id)
                .await
                .map(|run| (run, true));
        }
        let business_key = manga_pipeline_business_key(project_id, chapter_id);
        let input = UpsertWorkflowRunInput {
            business_key: business_key.clone(),
            workflow_kind: "manga_pipeline".to_string(),
            project_id: Some(project_id),
            root_project_id: None,
            source_snapshot_id: None,
            scope_table: Some("chapter".to_string()),
            scope_id: Some(chapter_id),
            chapter_id: Some(chapter_id),
            mode: None,
            input_fingerprint_json: Some(input_fingerprint),
            status: WORKFLOW_STATUS_RUNNING.to_string(),
            current_step_key: None,
            active_task_id: Some(task_id.clone()),
            can_resume: true,
            resume_block_reason: None,
            error_message: None,
        };
        if let Some(previous) = self
            .latest_workflow_run_by_business_key(&business_key)
            .await?
            .filter(|run| {
                run.workflow_kind == "manga_pipeline"
                    && run.status == WORKFLOW_STATUS_INTERRUPTED
                    && run.input_fingerprint_json == input.input_fingerprint_json
            })
        {
            return self
                .restart_interrupted_workflow_run_validated(previous.id, input)
                .await
                .map(|run| (run, false));
        }
        self.begin_workflow_run_validated(input)
            .await
            .map(|run| (run, false))
    }
}
