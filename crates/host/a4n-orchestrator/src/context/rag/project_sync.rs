use a4n_db::workflow::{UpsertWorkflowRunInput, WorkflowRunSummary};
use a4n_domain::workflow::{WORKFLOW_STATUS_COMPLETED, WORKFLOW_STATUS_RUNNING};
use a4n_error::AppError;
use a4n_rag_contract::{ProjectRagIndexSync, RagProjectRevision};
use serde_json::json;

use crate::OrchestratorContext;

use super::store::require_current_rag_revision;

const PROJECT_RAG_INDEX_WORKFLOW_KIND: &str = "project_rag_index";
const PROJECT_RAG_REBUILD_MODE: &str = "rebuild_after_project_change";

struct ProjectIndexSync {
    context: OrchestratorContext,
    revision: RagProjectRevision,
    run_id: i64,
    rebuild: bool,
    chapters: Vec<WorkflowRunSummary>,
    pending: Vec<WorkflowRunSummary>,
    finished: bool,
}

fn project_index_business_key(project_id: i64) -> String {
    format!("{PROJECT_RAG_INDEX_WORKFLOW_KIND}:{project_id}")
}

fn indexed_content_revision(run: Option<&WorkflowRunSummary>) -> i64 {
    // Legacy receipts without a revision establish freshness only for untouched projects.
    run.and_then(|run| run.input_fingerprint_json.as_ref())
        .and_then(|fingerprint| fingerprint.get("content_revision"))
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(0)
}

fn requires_rebuild(run: Option<&WorkflowRunSummary>, content_revision: i64) -> bool {
    indexed_content_revision(run) != content_revision
        || run.is_some_and(|run| {
            run.status != WORKFLOW_STATUS_COMPLETED
                && run.mode.as_deref() == Some(PROJECT_RAG_REBUILD_MODE)
        })
}

impl OrchestratorContext {
    async fn project_chapter_index_inputs(
        &self,
        project_id: i64,
    ) -> Result<Vec<WorkflowRunSummary>, AppError> {
        a4n_db::workflow::latest_project_chapter_workflow_runs(
            self.database.executor(),
            project_id,
            a4n_chapter_content_core::CHAPTER_CONTENT_SYNC_WORKFLOW_KIND,
        )
        .await
        .map_err(crate::workflow::workflow_read_app_error)
    }

    pub(super) async fn begin_project_rag_index_sync(
        &self,
        project_id: i64,
    ) -> Result<Box<dyn ProjectRagIndexSync>, AppError> {
        self.ensure_package_execution_enabled(a4n_api_contract::package::PackageId::VectorRag)
            .await?;
        let revision = self.rag_project_revision(project_id).await?;
        let chapters = self.project_chapter_index_inputs(project_id).await?;
        let pending = chapters
            .iter()
            .filter(|run| run.status != WORKFLOW_STATUS_COMPLETED)
            .cloned()
            .collect::<Vec<_>>();
        self.require_chapter_index_local_processing(&pending)
            .await?;
        let run = a4n_db::transaction::run_in_transaction(
            self.database.executor(),
            "登记完整项目索引",
            |tx| {
                Box::pin(async move {
                    let result = async {
                        a4n_db::generation::require_project_owner_lifecycle_active_for_update(
                            &tx, project_id,
                        )
                        .await
                        .map_err(crate::errors::generation_lifecycle_gate_error_to_app_error)?;
                        require_current_rag_revision(&tx, revision).await?;
                        let business_key = project_index_business_key(project_id);
                        let latest =
                        a4n_db::workflow::latest_workflow_run_summary_by_business_key_for_update(
                                &tx,
                                &business_key,
                            )
                            .await
                            .map_err(crate::workflow::workflow_read_app_error)?;
                        if latest
                            .as_ref()
                            .is_some_and(|run| run.status == WORKFLOW_STATUS_RUNNING)
                            && indexed_content_revision(latest.as_ref())
                                == revision.content_revision
                        {
                            return Err(AppError::InvalidState {
                                current: "project_index_running".into(),
                                operation: "再次启动完整项目索引".into(),
                            });
                        }
                        a4n_db::workflow::upsert_workflow_run_summary_in_transaction(
                            &tx,
                            UpsertWorkflowRunInput {
                                business_key,
                                workflow_kind: PROJECT_RAG_INDEX_WORKFLOW_KIND.into(),
                                project_id: Some(project_id),
                                root_project_id: None,
                                source_snapshot_id: None,
                                scope_table: Some("project".into()),
                                scope_id: Some(project_id),
                                chapter_id: None,
                                mode: Some(
                                    if requires_rebuild(latest.as_ref(), revision.content_revision)
                                    {
                                        PROJECT_RAG_REBUILD_MODE
                                    } else {
                                        "full_index"
                                    }
                                    .into(),
                                ),
                                input_fingerprint_json: Some(json!({
                                    "revision": uuid::Uuid::new_v4(),
                                    "content_revision": revision.content_revision,
                                })),
                                status: WORKFLOW_STATUS_RUNNING.into(),
                                current_step_key: Some("project_rag_index.sync".into()),
                                active_task_id: None,
                                can_resume: false,
                                resume_block_reason: Some("请重新执行完整项目索引".into()),
                                error_message: None,
                            },
                        )
                        .await
                        .map_err(crate::workflow::workflow_write_app_error)
                    }
                    .await;
                    (tx, result)
                }) as a4n_db::transaction::TransactionWork<'_, WorkflowRunSummary>
            },
        )
        .await?;
        Ok(Box::new(ProjectIndexSync {
            context: self.clone(),
            revision,
            run_id: run.id,
            rebuild: run.mode.as_deref() == Some(PROJECT_RAG_REBUILD_MODE),
            chapters,
            pending,
            finished: false,
        }))
    }

    pub(super) async fn project_rag_index_requires_rebuild(
        &self,
        project_id: i64,
    ) -> Result<bool, AppError> {
        let revision = self.rag_project_revision(project_id).await?;
        let latest = self.latest_project_index(project_id).await?;
        Ok(requires_rebuild(latest.as_ref(), revision.content_revision))
    }

    pub(crate) async fn require_project_rag_index_settled(
        &self,
        project_id: i64,
    ) -> Result<RagProjectRevision, AppError> {
        let revision = self.rag_project_revision(project_id).await?;
        let latest = self.latest_project_index(project_id).await?;
        if requires_rebuild(latest.as_ref(), revision.content_revision)
            || latest.is_some_and(|run| run.status != WORKFLOW_STATUS_COMPLETED)
        {
            return Err(AppError::InvalidState {
                current: "project_index_pending".into(),
                operation: "完整项目索引尚未成功，请重新执行索引后再检索".into(),
            });
        }
        Ok(revision)
    }

    async fn latest_project_index(
        &self,
        project_id: i64,
    ) -> Result<Option<WorkflowRunSummary>, AppError> {
        a4n_db::workflow::latest_workflow_run_summary_by_business_key(
            self.database.executor(),
            &project_index_business_key(project_id),
        )
        .await
        .map_err(crate::workflow::workflow_read_app_error)
    }
}

#[async_trait::async_trait]
impl ProjectRagIndexSync for ProjectIndexSync {
    fn revision(&self) -> RagProjectRevision {
        self.revision
    }

    fn requires_rebuild(&self) -> bool {
        self.rebuild
    }

    async fn finish(mut self: Box<Self>, error: Option<String>) -> Result<(), AppError> {
        let result = async {
            if let Some(error) = error {
                return Err(AppError::VectorStoreError(error));
            }
            require_current_rag_revision(self.context.database.executor(), self.revision).await?;
            let current = self
                .context
                .project_chapter_index_inputs(self.revision.project_id)
                .await?;
            if current.len() != self.chapters.len()
                || current
                    .iter()
                    .zip(&self.chapters)
                    .any(|(current, captured)| {
                        current.id != captured.id
                            || current.input_fingerprint_json != captured.input_fingerprint_json
                    })
            {
                return Err(AppError::InvalidState {
                    current: "project_index_source_changed".into(),
                    operation: "索引期间章节已变化，请重新执行完整项目索引".into(),
                });
            }
            self.context
                .complete_pending_chapter_indexes(self.revision.project_id, &self.pending)
                .await
        }
        .await;
        let status = if result.is_ok() {
            "completed"
        } else {
            "failed"
        };
        let error_message = result.as_ref().err().map(ToString::to_string);
        let finalized = self
            .context
            .mark_workflow_status(self.run_id, status, false, error_message.as_deref())
            .await;
        self.finished = true;
        match (result, finalized) {
            (result, Ok(_)) => result,
            (Ok(()), Err(error)) => Err(error),
            (Err(primary), Err(status_error)) => Err(AppError::Internal(anyhow::anyhow!(
                "完整索引失败: {primary}；终态写入失败: {status_error}"
            ))),
        }
    }
}

impl Drop for ProjectIndexSync {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        // HTTP cancellation can drop the future after vector writes have started.
        let context = self.context.clone();
        let run_id = self.run_id;
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            tracing::error!(
                run_id,
                "索引任务中断且运行时已退出，持久化状态等待下次启动恢复"
            );
            return;
        };
        runtime.spawn(async move {
            if let Err(error) = context
                .mark_workflow_status(
                    run_id,
                    "failed",
                    false,
                    Some("完整项目索引在完成前中断，请重新执行"),
                )
                .await
            {
                tracing::error!(run_id, %error, "保存索引中断状态失败");
            }
        });
    }
}
