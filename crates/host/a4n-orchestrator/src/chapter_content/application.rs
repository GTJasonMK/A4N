use a4n_api_contract::chapter::{ChapterContentSyncApplicationPort, ChapterDerivedCleanupHostPort};
use a4n_domain::project::ChapterDerivedCleanupArtifacts;
use a4n_error::AppError;
use async_trait::async_trait;

use crate::OrchestratorContext;

impl OrchestratorContext {
    pub async fn postprocess_chapter_derived_data_validated(
        &self,
        host_port: &dyn ChapterDerivedCleanupHostPort,
        chapter_id: i64,
    ) -> Result<(), AppError> {
        let chapter = self.chapter_by_id_for_analysis(chapter_id).await?;
        let lock = self.chapter_content_sync_lock(chapter.project_id, chapter.chapter_number);
        let _guard = lock.lock_owned().await;
        let run = self.begin_existing_chapter_content_sync(chapter_id).await?;
        self.settle_chapter_content_sync_run(host_port, &run)
            .await?;
        Ok(())
    }
    #[cfg(test)]
    pub(crate) async fn pending_index_runs(
        &self,
        project_id: i64,
    ) -> Result<Vec<a4n_db::workflow::WorkflowRunSummary>, AppError> {
        let runs = self.pending_chapter_index_runs(project_id).await?;
        self.require_chapter_index_local_processing(&runs).await?;
        Ok(runs)
    }

    pub(crate) async fn require_chapter_index_local_processing(
        &self,
        runs: &[a4n_db::workflow::WorkflowRunSummary],
    ) -> Result<(), AppError> {
        let ids = runs.iter().map(|run| run.id).collect::<Vec<_>>();
        let checkpoints =
            a4n_db::workflow::workflow_checkpoint_summaries_for_runs(&self.database, &ids)
                .await
                .map_err(crate::workflow::workflow_read_app_error)?;
        let mut by_run = std::collections::HashMap::<i64, Vec<_>>::new();
        for checkpoint in checkpoints {
            by_run
                .entry(checkpoint.workflow_run_id)
                .or_default()
                .push(checkpoint);
        }
        for run in runs {
            let local = by_run.get(&run.id).map(Vec::as_slice).unwrap_or_default();
            if run.status == a4n_domain::workflow::WORKFLOW_STATUS_RUNNING
                || !run.can_resume
                || !super::sync::content_sync_phase_completed(
                    run,
                    local,
                    a4n_chapter_content_core::CHAPTER_CONTENT_SYNC_POSTPROCESS_STEP,
                )?
            {
                return Err(AppError::InvalidState {
                    current: "chapter_postprocess_pending".into(),
                    operation: "本地章节资料尚未处理完成，不能构建索引".into(),
                });
            }
        }
        Ok(())
    }
}

#[async_trait]
impl ChapterContentSyncApplicationPort for OrchestratorContext {
    async fn settle(
        &self,
        host_port: &dyn ChapterDerivedCleanupHostPort,
        workflow_run_id: i64,
    ) -> Result<(), AppError> {
        let run = self.workflow_run_summary(workflow_run_id).await?;
        self.settle_chapter_content_sync_run(host_port, &run)
            .await
            .map(|_| ())
    }

    async fn resume(
        &self,
        host_port: &dyn ChapterDerivedCleanupHostPort,
        workflow_run_id: i64,
    ) -> Result<(), AppError> {
        let run = self.workflow_run_summary(workflow_run_id).await?;
        self.resume_chapter_content_sync_workflow_run_validated(host_port, &run)
            .await
            .map(|_| ())
    }

    async fn cleanup_derived_rag(
        &self,
        project_id: i64,
        chapter_id: i64,
        chapter_number: i32,
        artifacts: &ChapterDerivedCleanupArtifacts,
    ) -> Result<(), AppError> {
        self.cleanup_chapter_derived_rag(project_id, chapter_id, chapter_number, artifacts)
            .await
            .map_err(|error| AppError::InvalidState {
                current: "chapter_derived_rag_cleanup".to_string(),
                operation: error,
            })
    }
}
