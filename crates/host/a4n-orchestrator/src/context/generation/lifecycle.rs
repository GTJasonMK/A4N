//! Generation lifecycle gates, cancellation and cleanup coordination.

use super::read_subscribe::generation_task_handle;
use super::reservation::required_public_snapshot;
use super::*;

#[cfg(test)]
mod tests {
    use super::super::reservation::RootGenerationTaskReservationInput;
    use super::*;
    use a4n_db_models::models::{generation::generation_task_checkpoint, task::task_queue};
    use sea_orm::{ConnectionTrait, EntityTrait};

    #[tokio::test]
    async fn unsubmitted_generation_interruption_clears_queue_and_preserves_origin_without_agent_storage()
     {
        let db = Arc::new(a4n_migration::test_support::connect_test_database().await);
        a4n_db::package::ensure_host_package_states(
            db.as_ref(),
            &["ai-workflow".into(), "video".into()],
        )
        .await
        .unwrap();
        let user_id = crate::test_support::create_test_user(db.as_ref()).await;
        let project = a4n_db::project::create_project_record(
            db.as_ref(),
            a4n_db::project::CreateProjectRecordInput {
                user_id,
                title: "binding failure".into(),
                description: String::new(),
                project_type: "novel_long".into(),
            },
        )
        .await
        .unwrap();
        let context = crate::test_support::TestOrchestratorBuilder::new(db.clone())
            .build()
            .await;
        let meta = GenerationStartRequestMeta {
            start_request_id: uuid::Uuid::new_v4().to_string(),
            retry_of_task_id: None,
        };
        let mut starts = Vec::new();
        for _ in 0..2 {
            starts.push(context.generation.reserve_root_generation_task(RootGenerationTaskReservationInput {
                requested_by_user_id:user_id, initiator_package_id:Some(a4n_api_contract::package::PackageId::Agent), meta:&meta,
                business_key_json:serde_json::json!({"version":1,"test":"unsubmitted-agent"}),
                input_fingerprint_json:serde_json::json!({"test":"unsubmitted-agent"}),
                task_kind:TaskKind::LlmCall, priority:TaskPriority::High, delivery_mode:GenerationDeliveryMode::Stream,
                batch_policy:None, project_id:project.id, task_scope:"director_segment_prompt",
                target:GenerationTargetRef { kind:"visual_plan_segment".into(), id:"test".into(), revision:None },
            }).await.unwrap());
        }
        assert!(starts[0].created && starts[0].should_run);
        assert!(!starts[1].created && !starts[1].should_run);
        assert_eq!(starts[0].handle.task_id, starts[1].handle.task_id);
        db.execute_unprepared("DROP TABLE agent_execution CASCADE")
            .await
            .unwrap();
        let task = GenerationLifecycleTask {
            task_id: starts[0].handle.task_id.clone(),
            attempt: starts[0].handle.attempt,
            status: "reserved".into(),
        };
        context
            .interrupt_generation_destructive_task(
                &task,
                a4n_service_protocol::InterruptionReason::SessionOwnerLost,
                "Agent binding unavailable; no dispatch".into(),
            )
            .await
            .unwrap();
        let checkpoint = generation_task_checkpoint::Entity::find_by_id(&task.task_id)
            .one(db.as_ref())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(checkpoint.status, "interrupted");
        assert_eq!(checkpoint.initiator_package_id.as_deref(), Some("agent"));
        let queued = task_queue::Entity::find_by_id(&task.task_id)
            .one(db.as_ref())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(queued.status, "interrupted");
        assert_eq!(context.task_queue.queue_stats().high_priority_waiting, 0);
    }

    #[tokio::test]
    async fn recovered_generation_tasks_can_settle_without_memory_queue_entries() {
        let db = Arc::new(a4n_migration::test_support::connect_test_database().await);
        a4n_db::package::ensure_host_package_states(
            db.as_ref(),
            &["ai-workflow".into(), "video".into()],
        )
        .await
        .unwrap();
        let user_id = crate::test_support::create_test_user(db.as_ref()).await;
        let project = a4n_db::project::create_project_record(
            db.as_ref(),
            a4n_db::project::CreateProjectRecordInput {
                user_id,
                title: "generation recovery".into(),
                description: String::new(),
                project_type: "novel_long".into(),
            },
        )
        .await
        .unwrap();
        let context = crate::test_support::TestOrchestratorBuilder::new(db.clone())
            .build()
            .await;
        let mut tasks = Vec::new();
        for (label, running) in [("restart", false), ("reserved", false), ("running", true)] {
            let meta = GenerationStartRequestMeta {
                start_request_id: uuid::Uuid::new_v4().to_string(),
                retry_of_task_id: None,
            };
            let start = context
                .generation
                .reserve_root_generation_task(RootGenerationTaskReservationInput {
                    requested_by_user_id: user_id,
                    initiator_package_id: None,
                    meta: &meta,
                    business_key_json: serde_json::json!({"version": 1, "test": label}),
                    input_fingerprint_json: serde_json::json!({"test": label}),
                    task_kind: TaskKind::LlmCall,
                    priority: TaskPriority::High,
                    delivery_mode: GenerationDeliveryMode::Stream,
                    batch_policy: None,
                    project_id: project.id,
                    task_scope: "director_segment_prompt",
                    target: GenerationTargetRef {
                        kind: "visual_plan_segment".into(),
                        id: label.into(),
                        revision: None,
                    },
                })
                .await
                .unwrap();
            if running {
                let session = context
                    .generation
                    .session(&start.handle.task_id, start.handle.attempt)
                    .unwrap()
                    .unwrap();
                context
                    .generation
                    .terminal
                    .begin_running(&session)
                    .await
                    .unwrap();
            }
            tasks.push((
                label,
                GenerationLifecycleTask {
                    task_id: start.handle.task_id,
                    attempt: start.handle.attempt,
                    status: if running { "running" } else { "reserved" }.into(),
                },
            ));
        }
        drop(context);

        let recovered = crate::test_support::TestOrchestratorBuilder::new(db.clone())
            .build()
            .await;
        assert_eq!(recovered.task_queue.queue_stats().high_priority_waiting, 0);
        for (label, task) in tasks {
            if label == "restart" {
                recovered
                    .interrupt_generation_destructive_task(
                        &task,
                        a4n_service_protocol::InterruptionReason::HostRestartRecovery,
                        "restart recovery".into(),
                    )
                    .await
                    .unwrap();
            } else {
                let persisted =
                    a4n_db::generation::load_generation_task(db.as_ref(), &task.task_id)
                        .await
                        .unwrap();
                recovered
                    .generation
                    .session_for_authorized_task(&persisted)
                    .unwrap()
                    .unwrap();
                recovered
                    .request_generation_destructive_cancel(&task)
                    .await
                    .unwrap();
            }
            let expected = if label == "reserved" {
                "cancelled"
            } else {
                "interrupted"
            };
            let persisted = a4n_db::generation::load_generation_task(db.as_ref(), &task.task_id)
                .await
                .unwrap();
            assert_eq!(persisted.checkpoint.status, expected, "{label}");
            let queued = task_queue::Entity::find_by_id(&task.task_id)
                .one(db.as_ref())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(queued.status, expected, "{label}");
        }
    }
}

impl GenerationApplication {
    pub(super) fn session_for_authorized_task(
        &self,
        task: &PersistedGenerationTask,
    ) -> Result<Option<Arc<GenerationTaskSession>>, GenerationTerminalError> {
        let Some(snapshot) = task.public_snapshot.as_ref() else {
            return Ok(None);
        };
        if let Some(session) = self.session(&snapshot.task_id, snapshot.attempt)? {
            return Ok(Some(session));
        }
        self.terminal.restore_snapshot_only_session(task)
    }

    async fn begin_project_lifecycle_gate(
        &self,
        project_id: i64,
        user_id: i64,
        operation: ProjectLifecycleOperation,
    ) -> Result<ProjectLifecycleGateClaim, GenerationLifecycleGateError> {
        a4n_db::generation::begin_project_lifecycle_gate(
            self.connection(),
            project_id,
            user_id,
            operation,
        )
        .await
    }

    async fn begin_user_disable_gate(
        &self,
        caller_user_id: i64,
        user_id: i64,
    ) -> Result<UserLifecycleGateClaim, GenerationLifecycleGateError> {
        a4n_db::generation::begin_user_disable_gate(self.connection(), caller_user_id, user_id)
            .await
    }

    async fn active_generation_tasks_for_project(
        &self,
        project_id: i64,
    ) -> Result<Vec<GenerationLifecycleTask>, GenerationLifecycleGateError> {
        a4n_db::generation::active_generation_tasks_for_project(self.connection(), project_id).await
    }

    async fn active_generation_tasks_for_user(
        &self,
        user_id: i64,
    ) -> Result<Vec<GenerationLifecycleTask>, GenerationLifecycleGateError> {
        a4n_db::generation::active_generation_tasks_for_user(self.connection(), user_id).await
    }

    async fn active_generation_tasks(
        &self,
    ) -> Result<Vec<GenerationLifecycleTask>, GenerationLifecycleGateError> {
        a4n_db::generation::active_generation_tasks(self.connection()).await
    }

    async fn expire_generation_snapshot_bodies(
        &self,
        limit: usize,
    ) -> Result<u64, GenerationTaskLifecycleError> {
        a4n_db::generation::expire_generation_snapshot_bodies(self.connection(), limit).await
    }

    async fn purge_expired_generation_task_trees(
        &self,
        limit: usize,
    ) -> Result<u64, GenerationTaskLifecycleError> {
        a4n_db::generation::purge_expired_generation_task_trees(self.connection(), limit).await
    }

    async fn pending_lifecycle_operations(
        &self,
    ) -> Result<Vec<PendingLifecycleOperation>, GenerationLifecycleGateError> {
        a4n_db::generation::pending_lifecycle_operations(self.connection()).await
    }

    async fn request_destructive_cancel(
        &self,
        task: &GenerationLifecycleTask,
    ) -> Result<GenerationTerminalWriteOutcome, GenerationTerminalError> {
        let Some(session) = self.session(&task.task_id, task.attempt)? else {
            return Ok(GenerationTerminalWriteOutcome::NoLiveSession);
        };
        let was_reserved =
            session.snapshot().status == a4n_service_protocol::GenerationTaskStatus::Reserved;
        let outcome = self
            .terminal
            .request_cancel(
                &session,
                a4n_service_protocol::CancellationReason::Superseded,
            )
            .await?;
        let notified = self
            .task_queue
            .signal_generation_cancel(&task.task_id)
            .map_err(GenerationTerminalError::QueueSignal)?;
        Ok(self
            .settle_generation_cancel(
                &session,
                was_reserved,
                notified,
                "破坏性操作时未找到 live generation execution owner",
            )
            .await?
            .unwrap_or(outcome))
    }

    pub(crate) async fn request_generation_cancel(
        &self,
        requested_by_user_id: i64,
        task_id: &str,
        attempt: u32,
    ) -> Result<GenerationTaskHandle, GenerationTerminalError> {
        let targets = a4n_db::generation::generation_cancel_targets(
            self.connection(),
            requested_by_user_id,
            task_id,
            attempt,
        )
        .await?;
        let mut live = Vec::new();
        let mut missing = Vec::new();
        for target in &targets {
            let reason = if target.task_id == task_id {
                a4n_service_protocol::CancellationReason::UserRequested
            } else {
                a4n_service_protocol::CancellationReason::ParentCancelled
            };
            match self.session(&target.task_id, target.attempt)? {
                Some(session) => live.push((target.clone(), session, reason)),
                None => missing.push((target.clone(), reason)),
            }
        }

        for (target, _) in missing {
            self.terminal
                .interrupt_persisted_task(
                    &target.task_id,
                    target.attempt,
                    a4n_service_protocol::InterruptionReason::SessionOwnerLost,
                    Some("用户取消时未找到 live generation session".to_string()),
                    None,
                )
                .await?;
        }

        let requests = live
            .iter()
            .map(|(_, session, reason)| (Arc::clone(session), *reason))
            .collect();
        self.terminal.request_cancel_tree(requests).await?;

        let mut first_queue_error = None;
        for (target, session, _) in &live {
            match self.task_queue.signal_generation_cancel(&target.task_id) {
                Ok(notified) => {
                    self.settle_generation_cancel(
                        session,
                        target.status == GenerationTaskStatus::Reserved,
                        notified,
                        "用户取消时未找到 live generation execution owner",
                    )
                    .await?;
                }
                Err(error) => {
                    first_queue_error.get_or_insert(error);
                }
            }
        }
        if let Some(error) = first_queue_error {
            return Err(GenerationTerminalError::QueueSignal(error));
        }

        let snapshot = if let Some((_, session, _)) =
            live.iter().find(|(target, _, _)| target.task_id == task_id)
        {
            session.snapshot()
        } else {
            let persisted = a4n_db::generation::load_generation_task(self.connection(), task_id)
                .await
                .map_err(GenerationTaskLifecycleError::from)?;
            required_public_snapshot(persisted).map_err(GenerationTerminalError::Completion)?
        };
        Ok(generation_task_handle(&snapshot))
    }

    async fn settle_generation_cancel(
        &self,
        session: &Arc<GenerationTaskSession>,
        was_reserved: bool,
        notified: bool,
        owner_lost_summary: &str,
    ) -> Result<Option<GenerationTerminalWriteOutcome>, GenerationTerminalError> {
        let outcome = if was_reserved {
            self.terminal
                .cancel(session, None, None, Vec::new())
                .await?
        } else if !notified {
            self.terminal
                .interrupt(
                    session,
                    a4n_service_protocol::InterruptionReason::SessionOwnerLost,
                    Some(owner_lost_summary.to_string()),
                    None,
                    Vec::new(),
                )
                .await?
        } else {
            return Ok(None);
        };
        self.project_generation_queue_terminal(session)?;
        Ok(Some(outcome))
    }

    fn project_generation_queue_terminal(
        &self,
        session: &GenerationTaskSession,
    ) -> Result<(), GenerationTerminalError> {
        let snapshot = session.snapshot();
        let status = match snapshot.status {
            GenerationTaskStatus::Completed => TaskStatus::Completed,
            GenerationTaskStatus::Failed => TaskStatus::Failed {
                error: "generation task failed".to_string(),
            },
            GenerationTaskStatus::Cancelled => TaskStatus::Cancelled,
            GenerationTaskStatus::Interrupted => TaskStatus::Interrupted {
                reason: Some("generation task interrupted".to_string()),
            },
            status => {
                return Err(GenerationTerminalError::QueueSignal(
                    AppError::InvalidState {
                        current: format!("{status:?}"),
                        operation: "投影 generation 终态到内存队列".to_string(),
                    },
                ));
            }
        };
        self.task_queue
            .project_generation_terminal(&snapshot.task_id, status)
            .map_err(GenerationTerminalError::QueueSignal)
    }

    async fn interrupt_destructive_task(
        &self,
        task: &GenerationLifecycleTask,
        reason: a4n_service_protocol::InterruptionReason,
        summary: String,
    ) -> Result<GenerationTerminalWriteOutcome, GenerationTerminalError> {
        if let Some(session) = self.session(&task.task_id, task.attempt)? {
            let outcome = self
                .terminal
                .interrupt(&session, reason, Some(summary), None, Vec::new())
                .await?;
            self.project_generation_queue_terminal(&session)?;
            return Ok(outcome);
        }
        let outcome = self
            .terminal
            .interrupt_persisted_task(
                &task.task_id,
                task.attempt,
                reason,
                Some(summary.clone()),
                None,
            )
            .await?;
        if matches!(
            outcome,
            GenerationTerminalWriteOutcome::Persisted
                | GenerationTerminalWriteOutcome::RebuiltFromPersistedSnapshot
        ) {
            self.task_queue
                .project_generation_terminal(
                    &task.task_id,
                    TaskStatus::Interrupted {
                        reason: Some(summary),
                    },
                )
                .map_err(GenerationTerminalError::QueueSignal)?;
        }
        Ok(outcome)
    }
}

impl OrchestratorContext {
    pub(crate) async fn begin_generation_project_lifecycle_gate(
        &self,
        project_id: i64,
        user_id: i64,
        operation: ProjectLifecycleOperation,
    ) -> Result<ProjectLifecycleGateClaim, GenerationLifecycleGateError> {
        self.generation
            .begin_project_lifecycle_gate(project_id, user_id, operation)
            .await
    }

    pub(crate) async fn begin_generation_user_disable_gate(
        &self,
        caller_user_id: i64,
        user_id: i64,
    ) -> Result<UserLifecycleGateClaim, GenerationLifecycleGateError> {
        self.generation
            .begin_user_disable_gate(caller_user_id, user_id)
            .await
    }

    pub(crate) async fn active_generation_tasks_for_project(
        &self,
        project_id: i64,
    ) -> Result<Vec<GenerationLifecycleTask>, GenerationLifecycleGateError> {
        self.generation
            .active_generation_tasks_for_project(project_id)
            .await
    }

    pub(crate) async fn active_generation_tasks_for_user(
        &self,
        user_id: i64,
    ) -> Result<Vec<GenerationLifecycleTask>, GenerationLifecycleGateError> {
        self.generation
            .active_generation_tasks_for_user(user_id)
            .await
    }

    pub(crate) async fn active_generation_tasks(
        &self,
    ) -> Result<Vec<GenerationLifecycleTask>, GenerationLifecycleGateError> {
        self.generation.active_generation_tasks().await
    }

    pub(crate) async fn expire_generation_snapshot_bodies(
        &self,
        limit: usize,
    ) -> Result<u64, GenerationTaskLifecycleError> {
        self.generation
            .expire_generation_snapshot_bodies(limit)
            .await
    }

    pub(crate) async fn purge_expired_generation_task_trees(
        &self,
        limit: usize,
    ) -> Result<u64, GenerationTaskLifecycleError> {
        self.generation
            .purge_expired_generation_task_trees(limit)
            .await
    }

    pub(crate) async fn pending_generation_lifecycle_operations(
        &self,
    ) -> Result<Vec<PendingLifecycleOperation>, GenerationLifecycleGateError> {
        self.generation.pending_lifecycle_operations().await
    }

    pub(crate) async fn request_generation_destructive_cancel(
        &self,
        task: &GenerationLifecycleTask,
    ) -> Result<GenerationTerminalWriteOutcome, GenerationTerminalError> {
        self.generation.request_destructive_cancel(task).await
    }

    pub(crate) async fn request_generation_cancel(
        &self,
        requested_by_user_id: i64,
        task_id: &str,
        attempt: u32,
    ) -> Result<GenerationTaskHandle, GenerationTerminalError> {
        self.generation
            .request_generation_cancel(requested_by_user_id, task_id, attempt)
            .await
    }

    pub(crate) async fn interrupt_generation_destructive_task(
        &self,
        task: &GenerationLifecycleTask,
        reason: a4n_service_protocol::InterruptionReason,
        summary: String,
    ) -> Result<GenerationTerminalWriteOutcome, GenerationTerminalError> {
        self.generation
            .interrupt_destructive_task(task, reason, summary)
            .await
    }

    pub(crate) async fn restore_generation_project_lifecycle_gate(
        &self,
        project_id: i64,
        operation: ProjectLifecycleOperation,
    ) -> Result<(), GenerationLifecycleGateError> {
        a4n_db::generation::restore_project_lifecycle_gate(
            self.database.executor(),
            project_id,
            operation,
        )
        .await
    }

    pub(crate) async fn restore_generation_user_lifecycle_gate(
        &self,
        user_id: i64,
    ) -> Result<(), GenerationLifecycleGateError> {
        a4n_db::generation::restore_user_lifecycle_gate(self.database.executor(), user_id).await
    }

    pub(crate) async fn complete_generation_user_disable_gate(
        &self,
        user_id: i64,
    ) -> Result<(), GenerationLifecycleGateError> {
        a4n_db::generation::complete_user_disable_gate(self.database.executor(), user_id).await
    }

    pub(crate) async fn record_completed_generation_run(
        &self,
        input: RecordCompletedGenerationRunInput,
    ) -> Result<(), AppError> {
        self.generation.record_completed_generation_run(input).await
    }

    pub(crate) async fn record_completed_generation_run_with_checkpoint(
        &self,
        input: RecordCompletedGenerationRunWithCheckpointInput,
    ) -> Result<i64, AppError> {
        self.generation
            .record_completed_generation_run_with_checkpoint(input)
            .await
    }

    pub(crate) async fn attach_generation_runs_to_workflow_for_target(
        &self,
        input: AttachGenerationRunsToWorkflowInput,
    ) -> Result<usize, AppError> {
        self.generation
            .attach_generation_runs_to_workflow_for_target(input)
            .await
    }
}
