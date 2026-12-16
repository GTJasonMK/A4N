use super::AgentApplication;
use a4n_agent_runtime_contract::{
    AgentModelExecution, AgentModelInput, AgentModelPreparation, AgentModelReceipt, AgentModelTask,
    AgentTaskAccountingPort, AgentWorkflowNodeInput,
};
use a4n_db::agent::{AgentOwnedTask, AgentTaskExecutionInput};
use a4n_error::AppError;
use a4n_llm_provider_contract::ChatRequest;

impl AgentApplication {
    async fn require_model_task(&self, task: &AgentModelTask) -> Result<AgentOwnedTask, AppError> {
        match task {
            AgentModelTask::Workflow { workflow_run_id } => {
                self.require_workflow_initiator(*workflow_run_id).await?;
                Ok(AgentOwnedTask::Workflow(*workflow_run_id))
            }
            AgentModelTask::Generation { task_id, attempt } => {
                if *attempt == 0 || uuid::Uuid::parse_str(task_id).is_err() {
                    return Err(AppError::InvalidArgument(
                        "Generation task_id 或 attempt 无效".into(),
                    ));
                }
                let initiator = a4n_db::generation::generation_task_initiator_package_id(
                    self.executor(),
                    task_id,
                    *attempt,
                )
                .await
                .map_err(|error| AppError::Internal(error.into()))?;
                if initiator.as_deref() != Some("agent") {
                    return Err(AppError::InvalidArgument(
                        "Generation 未绑定 Agent 调用来源".into(),
                    ));
                }
                Ok(AgentOwnedTask::Generation {
                    task_id: task_id.clone(),
                    attempt: *attempt,
                })
            }
        }
    }

    async fn require_workflow_initiator(&self, workflow_run_id: i64) -> Result<(), AppError> {
        let initiator =
            a4n_db::workflow::workflow_run_initiator_package_id(self.executor(), workflow_run_id)
                .await
                .map_err(|error| match error {
                    a4n_db::workflow::WorkflowReadError::Database(error) => AppError::from(error),
                    a4n_db::workflow::WorkflowReadError::NotFound(message) => {
                        AppError::NotFound(message)
                    }
                    error => AppError::InvalidArgument(error.to_string()),
                })?;
        if initiator.as_deref() != Some("agent") {
            return Err(AppError::InvalidArgument(
                "Workflow 未绑定 Agent 调用来源".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use a4n_db::agent;
    use a4n_db_models::models::generation::workflow_run;
    use a4n_domain::agent::{
        AgentExecutionInput, AgentMessageInput, AgentThreadCreateInput, AgentTurnInput,
        AgentWorkflowOrigin,
    };
    use a4n_llm_provider_contract::provider::{
        ChatMessage, ChatResponse, LlmTraceContext, UsageInfo,
    };
    use chrono::Utc;
    use sea_orm::{ActiveModelTrait, Set};
    use serde_json::json;
    use std::sync::Arc;

    #[tokio::test]
    async fn workflow_model_reuses_reservations_rejects_changed_input_and_keeps_late_receipts() {
        let db = Arc::new(a4n_migration::test_support::connect_test_database().await);
        let app = AgentApplication::new(a4n_db::DbHandle::new(db.clone()));
        let thread = agent::create_thread(
            db.as_ref(),
            AgentThreadCreateInput {
                owner_user_id: 1,
                thread_kind: "subagent".into(),
                profile_id: "canvas".into(),
                title: None,
                project_id: None,
                resource_type: None,
                resource_id: None,
                canonical_binding_key: Some("canvas-accounting".into()),
                scope_json: json!({}),
                default_model_config_id: None,
                is_default: false,
            },
        )
        .await
        .unwrap();
        let (_, run, _) = agent::create_turn_with_run(
            db.as_ref(),
            AgentTurnInput {
                thread_id: thread.id,
                client_message_id: "request".into(),
                message: AgentMessageInput {
                    thread_id: thread.id,
                    turn_id: None,
                    run_id: None,
                    role: "user".into(),
                    sender_kind: "user".into(),
                    sender_thread_id: None,
                    client_message_id: Some("request".into()),
                    content: "生成节点".into(),
                    status: "complete".into(),
                    payload_json: None,
                },
                execution_mode: "autonomous".into(),
                model_override_json: None,
                budget_json: json!({"max_model_calls":1,"max_tokens":5000}),
                runtime_snapshot_required: false,
                trigger: "user".into(),
                goal: None,
            },
        )
        .await
        .unwrap();
        let claimed = agent::claim_runnable_run(db.as_ref(), "test-worker")
            .await
            .unwrap()
            .unwrap();
        let lease = claimed.lease_token.as_deref().unwrap();
        let start = agent::create_execution_for_run_lease(
            db.as_ref(),
            AgentExecutionInput {
                run_id: run.id,
                execution_key: "start".into(),
                execution_kind: "tool_call".into(),
                status: "prepared".into(),
                tool_name: Some("run_canvas_graph".into()),
                effect: Some("read".into()),
                replay_policy: Some("safe".into()),
                arguments_json: Some(json!({"input":{"graph_id":7}})),
                resource_preconditions_json: None,
            },
            lease,
        )
        .await
        .unwrap();
        agent::update_execution_for_run_lease(
            db.as_ref(),
            run.id,
            lease,
            start.id,
            "running",
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap();
        let now = Utc::now().naive_utc();
        let workflow = workflow_run::ActiveModel {
            business_key: Set("canvas-accounting".into()),
            workflow_kind: Set("video_canvas_graph".into()),
            scope_table: Set(Some("canvas_graph".into())),
            scope_id: Set(Some(7)),
            status: Set("running".into()),
            can_resume: Set(true),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(db.as_ref())
        .await
        .unwrap();
        let mut request = ChatRequest::system_user("rules", "镜头", None, None);
        request.trace_context = Some(LlmTraceContext {
            input_fingerprint_sha256: Some("original-input".into()),
            project_id: None,
            root_project_id: None,
            workflow: "video_canvas_graph".into(),
            step_key: "model".into(),
            generation_run_id: None,
            workflow_run_id: Some(workflow.id),
            call_key: Some("node:1:model".into()),
            context_plan_json: None,
            context_pack_refs_json: None,
        });
        let mut input = AgentModelInput {
            task: AgentModelTask::Workflow {
                workflow_run_id: workflow.id,
            },
            call_key: "node:1:model".into(),
            request: request.snapshot_value().unwrap(),
            max_output_tokens: Some(100),
        };
        assert!(
            app.prepare_model(input.clone())
                .await
                .unwrap_err()
                .to_string()
                .contains("未绑定")
        );
        workflow_run::ActiveModel {
            id: Set(workflow.id),
            initiator_package_id: Set(Some("agent".into())),
            ..Default::default()
        }
        .update(db.as_ref())
        .await
        .unwrap();
        agent::bind_owned_workflow(
            db.as_ref(),
            &AgentWorkflowOrigin {
                run_id: run.id,
                execution_id: start.id,
                lease_token: lease.into(),
            },
            workflow.id,
        )
        .await
        .unwrap();
        input.max_output_tokens = None;
        assert!(matches!(
            app.prepare_model(input.clone()).await.unwrap(),
            AgentModelPreparation::OutputLimitRequired
        ));
        input.max_output_tokens = Some(100);
        let AgentModelPreparation::Ready(prepared) =
            app.prepare_model(input.clone()).await.unwrap()
        else {
            panic!("prepared model required")
        };
        assert!(
            app.record_model(AgentModelReceipt {
                task: AgentModelTask::Workflow {
                    workflow_run_id: workflow.id
                },
                execution_id: start.id,
                response: None,
                error: None,
            })
            .await
            .unwrap_err()
            .to_string()
            .contains("其他类型")
        );
        assert!(prepared.requires_usage);
        let original =
            ChatRequest::from_snapshot_value(prepared.execution.arguments_json.clone().unwrap())
                .unwrap();
        assert_eq!(original.max_tokens, Some(100));
        assert!(original.stream_include_usage);
        let AgentModelPreparation::Ready(duplicate) =
            app.prepare_model(input.clone()).await.unwrap()
        else {
            panic!("original execution required")
        };
        assert_eq!(duplicate.execution.id, prepared.execution.id);
        let mut changed = input.clone();
        let mut changed_request = ChatRequest::from_snapshot_value(changed.request).unwrap();
        changed_request
            .trace_context
            .as_mut()
            .unwrap()
            .input_fingerprint_sha256 = Some("changed".into());
        changed.request = changed_request.snapshot_value().unwrap();
        assert!(
            app.prepare_model(changed)
                .await
                .unwrap_err()
                .to_string()
                .contains("原输入不一致")
        );
        let mut second = input.clone();
        second.call_key = "node:2:model".into();
        let mut second_request = ChatRequest::from_snapshot_value(second.request).unwrap();
        second_request.trace_context.as_mut().unwrap().call_key = Some(second.call_key.clone());
        second.request = second_request.snapshot_value().unwrap();
        assert!(
            app.prepare_model(second).await.is_err(),
            "one shared model budget must not admit a second call"
        );
        let mut receipt = AgentModelReceipt {
            task: AgentModelTask::Workflow {
                workflow_run_id: workflow.id,
            },
            execution_id: prepared.execution.id,
            response: None,
            error: None,
        };
        app.record_model(receipt.clone()).await.unwrap();
        agent::cancel_run_tree(db.as_ref(), run.id, Some("cancel during model"))
            .await
            .unwrap();
        let response = ChatResponse {
            message: ChatMessage::assistant("完成"),
            usage: Some(UsageInfo {
                prompt_tokens: 10,
                completion_tokens: 4,
                total_tokens: 14,
                prompt_cache_hit_tokens: None,
                prompt_cache_miss_tokens: None,
                prompt_cache_write_tokens: None,
            }),
            finish_reason: Some("stop".into()),
            reasoning_content: None,
        };
        receipt.response = Some(serde_json::to_value(response).unwrap());
        app.record_model(receipt.clone()).await.unwrap();
        app.record_model(receipt.clone()).await.unwrap();
        let mut changed_receipt = receipt.clone();
        changed_receipt.error = Some("different outcome".into());
        assert!(app.record_model(changed_receipt).await.is_err());
        input.max_output_tokens = None;
        let AgentModelPreparation::Ready(replay) = app.prepare_model(input).await.unwrap() else {
            panic!("saved response must not require a current model limit")
        };
        assert_eq!(replay.execution.id, prepared.execution.id);
        assert!(replay.execution.result_json.is_some());
        assert_eq!(
            app.run_budget_snapshot(run.id)
                .await
                .unwrap()
                .remaining
                .max_tokens,
            Some(4986)
        );
    }
}

#[async_trait::async_trait]
impl AgentTaskAccountingPort for AgentApplication {
    async fn record_node(&self, input: AgentWorkflowNodeInput) -> Result<(), AppError> {
        self.require_workflow_initiator(input.workflow_run_id)
            .await?;
        if input.step.trim().is_empty()
            || !matches!(input.status.as_str(), "running" | "completed" | "failed")
        {
            return Err(AppError::InvalidArgument(
                "Canvas 节点回执步骤或状态无效".into(),
            ));
        }
        self.record_workflow_node_execution(
            input.workflow_run_id,
            &input.step,
            &input.status,
            &input.input,
            input.artifacts.as_ref(),
            input.error.as_deref(),
        )
        .await
    }

    async fn prepare_model(
        &self,
        input: AgentModelInput,
    ) -> Result<AgentModelPreparation, AppError> {
        let task = self.require_model_task(&input.task).await?;
        if input.call_key.trim().is_empty() || input.max_output_tokens == Some(0) {
            return Err(AppError::InvalidArgument(
                "Agent 模型调用标识或输出上限无效".into(),
            ));
        }
        let owner = match &task {
            AgentOwnedTask::Workflow(id) => self.workflow_owner(*id).await?,
            AgentOwnedTask::Generation { task_id, attempt } => {
                self.generation_owner(task_id, *attempt).await?
            }
        }
        .ok_or_else(|| AppError::InvalidArgument("任务的 Agent 启动归属已丢失".into()))?;
        let mut request = ChatRequest::from_snapshot_value(input.request)?;
        let workflow_run_id = match input.task {
            AgentModelTask::Workflow { workflow_run_id } => Some(workflow_run_id),
            AgentModelTask::Generation { .. } => None,
        };
        if !request.trace_context.as_ref().is_some_and(|trace| {
            trace.workflow_run_id == workflow_run_id
                && trace.call_key.as_deref() == Some(input.call_key.as_str())
        }) {
            return Err(AppError::InvalidArgument(
                "Agent 模型请求 trace 与任务调用不一致".into(),
            ));
        }
        let fingerprint = request
            .trace_context
            .as_ref()
            .and_then(|trace| trace.input_fingerprint_sha256.as_ref())
            .filter(|fingerprint| !fingerprint.is_empty())
            .ok_or_else(|| AppError::InvalidArgument("Agent 模型请求缺少输入指纹".into()))?
            .clone();
        let execution = if let Some(execution) = self
            .execution_by_key(owner.id, &task.execution_key(true, &input.call_key))
            .await?
        {
            if task
                .preconditions()
                .as_object()
                .unwrap()
                .iter()
                .any(|(key, value)| {
                    execution
                        .resource_preconditions_json
                        .as_ref()
                        .and_then(|p| p.get(key))
                        != Some(value)
                })
            {
                return Err(AppError::InvalidArgument(
                    "Agent 模型执行不属于当前任务 attempt".into(),
                ));
            }
            let original = ChatRequest::from_snapshot_value(
                execution
                    .arguments_json
                    .clone()
                    .ok_or_else(|| AppError::InvalidArgument("Agent 模型缺少持久请求".into()))?,
            )?;
            if original
                .trace_context
                .as_ref()
                .and_then(|trace| trace.input_fingerprint_sha256.as_ref())
                != Some(&fingerprint)
            {
                return Err(AppError::InvalidArgument(
                    "Agent 模型恢复请求与原输入不一致".into(),
                ));
            }
            execution
        } else {
            let Some(max_output_tokens) = input.max_output_tokens else {
                return Ok(AgentModelPreparation::OutputLimitRequired);
            };
            self.bound_model_request(owner.id, &mut request, max_output_tokens)
                .await?;
            self.prepare_task_execution(AgentTaskExecutionInput {
                task,
                execution_key: input.call_key,
                tool_name: None,
                arguments: request.snapshot_value()?,
                input_message_id: None,
                base_input_fingerprint: None,
            })
            .await?
            .ok_or_else(|| AppError::InvalidArgument("模型的 Agent 启动归属已丢失".into()))?
        };
        let requires_usage = self
            .run_budget_snapshot(execution.run_id)
            .await?
            .remaining
            .max_tokens
            .is_some();
        Ok(AgentModelPreparation::Ready(AgentModelExecution {
            execution,
            requires_usage,
        }))
    }

    async fn record_model(&self, input: AgentModelReceipt) -> Result<(), AppError> {
        let task = self.require_model_task(&input.task).await?;
        let execution = a4n_db::agent::execution_by_id(self.executor(), input.execution_id)
            .await
            .map_err(super::agent_db_error_to_app)?
            .ok_or_else(|| AppError::NotFound("Agent 模型 execution 不存在".into()))?;
        if execution.execution_kind != "model_call" {
            return Err(AppError::InvalidArgument(
                "Agent 模型回执不能更新其他类型的 execution".into(),
            ));
        }
        self.record_task_execution(&task, input.execution_id, input.response, None, input.error)
            .await
    }
}
