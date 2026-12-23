use a4n_api_contract::canvas::CanvasRunSummary;
use a4n_api_contract::package::PackageId;
use a4n_canvas_contract::{
    CanvasNodeApplicationInput, CanvasNodeRun, CanvasNodeTarget, CanvasNodeWorkerPort,
    media_node::{ApplyCanvasMediaArtifactInput, CanvasMediaArtifactAction},
};
use a4n_error::AppError;
use serde_json::Value;

use crate::{
    OrchestratorContext,
    workflow::{
        UpsertWorkflowCheckpointInput, WORKFLOW_STATUS_CANCELLED, WORKFLOW_STATUS_COMPLETED,
        WORKFLOW_STATUS_FAILED, WORKFLOW_STATUS_RUNNING, WorkflowProgressEventInput,
    },
};

#[cfg(test)]
mod tests {
    use super::*;
    use a4n_test_support::workflow::WorkflowRunModelBuilder;
    use sea_orm::{
        ActiveModelTrait, ConnectionTrait, DbBackend, IntoActiveModel, NotSet, Statement,
    };
    use std::sync::Arc;

    #[tokio::test]
    async fn ordinary_canvas_checkpoint_does_not_read_agent_tables() {
        let db = Arc::new(a4n_migration::test_support::connect_test_database().await);
        let context = crate::test_support::TestOrchestratorBuilder::new(db.clone())
            .with_agent_task_accounting(Arc::new(
                crate::test_support::UnavailableAgentWorkflowAccounting,
            ))
            .build()
            .await;
        let mut run = WorkflowRunModelBuilder::new(
            1,
            "canvas-without-agent",
            "video_canvas_graph",
            WORKFLOW_STATUS_RUNNING,
            chrono::Utc::now().naive_utc(),
        )
        .build()
        .into_active_model();
        run.id = NotSet;
        let run = run.insert(db.as_ref()).await.unwrap();
        // Removing the SQL name proves that no optional Agent lookup occurs.
        db.execute(Statement::from_string(
            DbBackend::Postgres,
            "ALTER TABLE agent_execution RENAME TO unavailable_agent_execution",
        ))
        .await
        .unwrap();
        context
            .record_canvas_node_checkpoint(
                run.id,
                "node:1".into(),
                WORKFLOW_STATUS_RUNNING,
                serde_json::json!({"node_id": 1}),
                None,
                None,
                false,
            )
            .await
            .expect("ordinary Canvas must persist without Agent storage");
        assert_eq!(
            a4n_db::workflow::workflow_run_model_by_id(db.as_ref(), run.id)
                .await
                .unwrap()
                .current_step_key
                .as_deref(),
            Some("node:1")
        );
    }

    #[tokio::test]
    async fn canvas_checkpoint_rejects_unknown_or_lost_initiator() {
        let db = Arc::new(a4n_migration::test_support::connect_test_database().await);
        let context = crate::test_support::TestOrchestratorBuilder::new(db.clone())
            .build()
            .await;
        for initiator in ["agent", "unregistered"] {
            let mut run = WorkflowRunModelBuilder::new(
                1,
                format!("canvas-{initiator}"),
                "video_canvas_graph",
                WORKFLOW_STATUS_RUNNING,
                chrono::Utc::now().naive_utc(),
            )
            .build();
            run.initiator_package_id = Some(initiator.into());
            let mut run = run.into_active_model();
            run.id = NotSet;
            let run = run.insert(db.as_ref()).await.unwrap();
            let error = context
                .record_canvas_node_checkpoint(
                    run.id,
                    "node:1".into(),
                    WORKFLOW_STATUS_RUNNING,
                    serde_json::json!({"node_id": 1}),
                    None,
                    None,
                    false,
                )
                .await
                .expect_err("optional initiator failures must block dispatch");
            assert!(error.to_string().contains(if initiator == "agent" {
                "Agent 启动归属已丢失"
            } else {
                "尚不支持"
            }));
            assert!(
                a4n_db::workflow::workflow_checkpoint_step_statuses(db.as_ref(), run.id)
                    .await
                    .unwrap()
                    .is_empty()
            );
        }
    }

    #[tokio::test]
    async fn agent_canvas_checkpoint_does_not_fall_back_when_worker_is_unavailable() {
        let db = Arc::new(a4n_migration::test_support::connect_test_database().await);
        let context = crate::test_support::TestOrchestratorBuilder::new(db.clone())
            .with_agent_task_accounting(Arc::new(
                crate::test_support::UnavailableAgentWorkflowAccounting,
            ))
            .build()
            .await;
        let mut run = WorkflowRunModelBuilder::new(
            1,
            "agent-worker-unavailable",
            "video_canvas_graph",
            WORKFLOW_STATUS_RUNNING,
            chrono::Utc::now().naive_utc(),
        )
        .build();
        run.initiator_package_id = Some("agent".into());
        let mut run = run.into_active_model();
        run.id = NotSet;
        let run = run.insert(db.as_ref()).await.unwrap();
        let error = context
            .record_canvas_node_checkpoint(
                run.id,
                "node:1".into(),
                WORKFLOW_STATUS_RUNNING,
                serde_json::json!({}),
                None,
                None,
                false,
            )
            .await
            .unwrap_err();
        assert!(error.to_string().contains("Agent Worker unavailable"));
        assert!(
            a4n_db::workflow::workflow_checkpoint_step_statuses(db.as_ref(), run.id)
                .await
                .unwrap()
                .is_empty()
        );
    }
}

pub(crate) struct CanvasNodeLifecycle {
    pub(crate) run: CanvasNodeRun,
    pub(crate) target: CanvasNodeTarget,
    user_id: i64,
    pub(crate) mode: String,
    pub(crate) step_key: String,
    pub(crate) input_json: Value,
    pub(crate) generation_spec_id: Option<i64>,
}

impl CanvasNodeLifecycle {
    fn media_artifact_input(
        &self,
        action: CanvasMediaArtifactAction,
    ) -> ApplyCanvasMediaArtifactInput {
        ApplyCanvasMediaArtifactInput {
            target: self.target,
            workflow_run_id: self.run.workflow_run_id,
            graph_version: self.run.graph_version,
            action,
        }
    }

    pub(crate) async fn begin_media_artifact(
        &mut self,
        worker: &dyn CanvasNodeWorkerPort,
    ) -> Result<(), AppError> {
        let started = worker
            .apply_media_artifact(
                self.user_id,
                self.media_artifact_input(CanvasMediaArtifactAction::Begin),
            )
            .await?;
        self.generation_spec_id = Some(started.generation_spec_id);
        Ok(())
    }
}

impl OrchestratorContext {
    pub(crate) async fn start_canvas_node_execution(
        &self,
        request: &CanvasNodeApplicationInput,
        graph_version: i32,
        input_json: Value,
        generation_package: Option<PackageId>,
    ) -> Result<CanvasNodeLifecycle, AppError> {
        let step_key = a4n_domain::canvas::canvas_node_step_key(request.node_id)
            .map_err(AppError::InvalidArgument)?;
        let mut input_json = input_json;
        let input = input_json.as_object_mut().ok_or_else(|| {
            AppError::InvalidArgument("Canvas 节点运行输入必须是 JSON object".to_string())
        })?;
        input.insert("graph_version".to_string(), Value::from(graph_version));
        let run = if let Some(run) = request.shared_run {
            if run.graph_version != graph_version {
                return Err(AppError::InvalidState {
                    current: format!("canvas_graph_version:{}", graph_version),
                    operation: format!("工作流要求图版本 {}", run.graph_version),
                });
            }
            run
        } else {
            let run = self
                .begin_canvas_node_step_workflow_validated(
                    request.project_id,
                    request.graph_id,
                    &request.mode,
                    &step_key,
                    input_json.clone(),
                    generation_package,
                )
                .await?;
            CanvasNodeRun {
                workflow_run_id: run.id,
                finalize_on_success: true,
                graph_version,
            }
        };
        self.record_canvas_node_checkpoint(
            run.workflow_run_id,
            step_key.clone(),
            WORKFLOW_STATUS_RUNNING,
            input_json.clone(),
            None,
            None,
            false,
        )
        .await?;
        Ok(CanvasNodeLifecycle {
            run,
            target: request.target(),
            user_id: request.user_id,
            mode: request.mode.clone(),
            step_key,
            input_json,
            generation_spec_id: None,
        })
    }

    pub(crate) async fn record_canvas_node_checkpoint(
        &self,
        workflow_run_id: i64,
        step_key: String,
        status: &str,
        input_json: Value,
        artifacts_json: Option<Value>,
        error_message: Option<String>,
        completed: bool,
    ) -> Result<(), AppError> {
        let message = match status {
            WORKFLOW_STATUS_RUNNING => format!("画布节点运行中: {step_key}"),
            WORKFLOW_STATUS_COMPLETED => format!("画布节点已完成: {step_key}"),
            WORKFLOW_STATUS_FAILED => format!("画布节点失败: {step_key}"),
            other => {
                return Err(AppError::InvalidArgument(format!(
                    "画布节点 checkpoint 状态无效: {other}"
                )));
            }
        };
        if let Some(agent) = self.canvas_agent(workflow_run_id).await? {
            agent
                .record_node(a4n_agent_runtime_contract::AgentWorkflowNodeInput {
                    workflow_run_id,
                    step: step_key.clone(),
                    status: status.into(),
                    input: input_json.clone(),
                    artifacts: artifacts_json.clone(),
                    error: error_message.clone(),
                })
                .await?;
        }
        if status != WORKFLOW_STATUS_COMPLETED {
            self.mark_workflow_current_step(workflow_run_id, &step_key)
                .await?;
        }
        self.upsert_workflow_checkpoint(UpsertWorkflowCheckpointInput {
            workflow_run_id,
            step_key: step_key.clone(),
            step_order: 0,
            status: status.to_string(),
            input_fingerprint_sha256: None,
            input_fingerprint_json: Some(input_json),
            checkpoint_json: None,
            artifacts_json,
            generation_run_ids_json: None,
            error_message,
            completed,
        })
        .await?;
        self.record_workflow_progress_event(WorkflowProgressEventInput {
            workflow_run_id,
            task_id: None,
            current: if status == WORKFLOW_STATUS_RUNNING {
                0
            } else {
                1
            },
            total: 1,
            message: &message,
            meta: None,
        })
        .await?;
        Ok(())
    }

    pub(crate) async fn finish_canvas_node_success(
        &self,
        lifecycle: &CanvasNodeLifecycle,
    ) -> Result<CanvasRunSummary, AppError> {
        if lifecycle.run.finalize_on_success {
            self.complete_workflow_run_validated(lifecycle.run.workflow_run_id)
                .await?;
        }
        Ok(CanvasRunSummary {
            workflow_run_id: lifecycle.run.workflow_run_id,
            project_id: lifecycle.target.project_id,
            graph_id: lifecycle.target.graph_id,
            mode: lifecycle.mode.clone(),
            status: WORKFLOW_STATUS_COMPLETED.to_string(),
            error_message: None,
        })
    }

    pub(crate) async fn finish_canvas_node_with_artifacts(
        &self,
        lifecycle: &CanvasNodeLifecycle,
        artifacts_json: Value,
    ) -> Result<CanvasRunSummary, AppError> {
        self.record_canvas_node_checkpoint(
            lifecycle.run.workflow_run_id,
            lifecycle.step_key.clone(),
            WORKFLOW_STATUS_COMPLETED,
            lifecycle.input_json.clone(),
            Some(artifacts_json),
            None,
            true,
        )
        .await?;
        self.finish_canvas_node_success(lifecycle).await
    }

    pub(crate) async fn finish_canvas_media_node(
        &self,
        lifecycle: &CanvasNodeLifecycle,
        worker: &dyn CanvasNodeWorkerPort,
        generated_id: i64,
    ) -> Result<CanvasRunSummary, AppError> {
        let published = worker
            .apply_media_artifact(
                lifecycle.user_id,
                lifecycle.media_artifact_input(CanvasMediaArtifactAction::Publish { generated_id }),
            )
            .await?;
        if Some(published.generation_spec_id) != lifecycle.generation_spec_id {
            return Err(AppError::ConfigError(
                "Canvas Worker 返回的媒体生成规格不一致".into(),
            ));
        }
        let artifacts = published.artifacts.ok_or_else(|| {
            AppError::ConfigError("Canvas Worker 未返回已发布的媒体节点产物".into())
        })?;
        self.finish_canvas_node_with_artifacts(lifecycle, artifacts)
            .await
    }

    pub(crate) async fn fail_canvas_node(
        &self,
        lifecycle: CanvasNodeLifecycle,
        primary: AppError,
    ) -> Result<CanvasRunSummary, AppError> {
        let message = primary.to_string();
        let mut state_errors = Vec::new();
        if let Some(spec_id) = lifecycle.generation_spec_id
            && let Err(error) = self
                .mark_canvas_generation_spec_status_record(spec_id, WORKFLOW_STATUS_FAILED)
                .await
        {
            state_errors.push(format!("generation spec 失败状态写入失败: {error}"));
        }
        if let Err(error) = self
            .record_canvas_node_checkpoint(
                lifecycle.run.workflow_run_id,
                lifecycle.step_key,
                WORKFLOW_STATUS_FAILED,
                lifecycle.input_json,
                None,
                Some(message.clone()),
                true,
            )
            .await
        {
            state_errors.push(format!("节点失败 checkpoint 写入失败: {error}"));
        }
        let failed = match self
            .fail_workflow_run_validated(lifecycle.run.workflow_run_id, message.as_str())
            .await
        {
            Ok(run) => Some(run),
            Err(error) => {
                state_errors.push(format!("workflow 失败状态写入失败: {error}"));
                None
            }
        };
        if !state_errors.is_empty() {
            return Err(AppError::Internal(anyhow::anyhow!(
                "{message}；{}",
                state_errors.join("；")
            )));
        }
        let failed = failed.expect("state_errors 为空时 workflow failure 必须存在");
        Ok(CanvasRunSummary {
            workflow_run_id: failed.id,
            project_id: lifecycle.target.project_id,
            graph_id: lifecycle.target.graph_id,
            mode: lifecycle.mode,
            status: failed.status,
            error_message: Some(message),
        })
    }

    pub(crate) async fn finish_canvas_node_error(
        &self,
        lifecycle: CanvasNodeLifecycle,
        primary: AppError,
    ) -> Result<CanvasRunSummary, AppError> {
        if matches!(&primary, AppError::Cancelled) {
            self.cancel_workflow_run_and_interrupt_videos(
                lifecycle.run.workflow_run_id,
                &primary.to_string(),
            )
            .await?;
        }
        let cancellation_reason = self
            .canvas_workflow_cancellation_reason(lifecycle.run.workflow_run_id)
            .await
            .map_err(|status_error| {
                AppError::Internal(anyhow::anyhow!(
                    "{primary}；画布 workflow 取消状态复验失败: {status_error}"
                ))
            })?;
        if let Some(message) = cancellation_reason {
            if let Some(spec_id) = lifecycle.generation_spec_id {
                self.mark_canvas_generation_spec_status_record(spec_id, WORKFLOW_STATUS_CANCELLED)
                    .await
                    .map_err(|error| {
                        AppError::Internal(anyhow::anyhow!(
                            "{message}；generation spec 取消状态写入失败: {error}"
                        ))
                    })?;
            }
            return Ok(CanvasRunSummary {
                workflow_run_id: lifecycle.run.workflow_run_id,
                project_id: lifecycle.target.project_id,
                graph_id: lifecycle.target.graph_id,
                mode: lifecycle.mode,
                status: WORKFLOW_STATUS_CANCELLED.to_string(),
                error_message: Some(message),
            });
        }
        self.fail_canvas_node(lifecycle, primary).await
    }

    pub(crate) async fn canvas_workflow_cancellation_reason(
        &self,
        workflow_run_id: i64,
    ) -> Result<Option<String>, AppError> {
        let run = self
            .workflow_run_status_record_by_id(workflow_run_id)
            .await?;
        if run.status != WORKFLOW_STATUS_CANCELLED {
            return Ok(None);
        }
        let reason = run
            .error_message
            .filter(|reason| !reason.trim().is_empty())
            .ok_or_else(|| AppError::InvalidState {
                current: format!("cancelled_workflow_without_reason:{workflow_run_id}"),
                operation: "读取画布 workflow 取消原因".to_string(),
            })?;
        Ok(Some(reason))
    }
}
