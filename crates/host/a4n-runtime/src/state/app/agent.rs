use super::*;

impl AppState {
    pub(crate) fn agent_generation_binding_application(
        &self,
    ) -> &dyn a4n_agent_runtime_contract::AgentGenerationBindingApplicationPort {
        self.agent.generation_binding_application.as_ref()
    }
    pub(crate) async fn lock_agent_admission(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.agent_runtime_shared.lock_agent_admission().await
    }

    /// Installs the host-owned command dispatch used by dynamically discovered
    /// Agent tools. Hosts may replace the dispatcher during startup, but a
    /// missing dispatcher is surfaced as an error instead of a fake success.
    pub fn set_agent_host_dispatcher(
        &self,
        dispatcher: AgentHostCommandDispatcher,
    ) -> Result<(), a4n_error::AppError> {
        let slot = self.agent_host_dispatcher.clone();
        // Startup calls this synchronously before any user-visible Agent work.
        // Avoid exposing a second async initialization protocol just for one
        // callback slot.
        let mut guard = slot
            .try_write()
            .map_err(|_| a4n_error::AppError::InvalidState {
                current: "Agent host dispatcher 正在使用，无法替换".into(),
                operation: "注册 Agent Host command dispatch".into(),
            })?;
        *guard = Some(dispatcher);
        Ok(())
    }

    pub(crate) async fn dispatch_agent_host_command(
        &self,
        user_id: i64,
        scope: &a4n_api_contract::agent::AgentScope,
        command: String,
        args: Value,
        worker_request: &WorkerEnvelope<AgentRunPayload>,
        execution_id: Option<i64>,
    ) -> Result<Value, a4n_error::AppError> {
        let run_id = worker_request.payload.run_id;
        let runtime_config_snapshot = self
            .agent_runtime_snapshot(run_id)
            .await
            .map(serde_json::to_value)
            .transpose()?;
        let payload = AgentHostCommandPayload {
            run_id,
            turn_id: worker_request.payload.turn_id,
            scope: scope.clone(),
            execution_id,
            command: command.clone(),
            arguments: args,
            runtime_config_snapshot,
        };
        payload
            .validate()
            .map_err(|error| a4n_error::AppError::InvalidState {
                current: format!("Agent Host command payload 无效: {error}"),
                operation: "构造 Agent Host command request".into(),
            })?;
        let host_key = execution_id
            .map(|id| format!("execution:{id}"))
            .unwrap_or_else(|| format!("command:{command}"));
        let request_id = format!("{}:host:{host_key}", worker_request.request_id);
        let request = WorkerEnvelope {
            schema_version: worker_request.schema_version,
            request_id: request_id.clone(),
            trace_id: worker_request.trace_id.clone(),
            principal: worker_request.principal.clone(),
            operation_id: AGENT_HOST_COMMAND_OPERATION.into(),
            idempotency_key: format!("{}:host:{host_key}", worker_request.idempotency_key),
            project_id: worker_request.project_id,
            root_project_id: worker_request.root_project_id,
            target_revision: worker_request.target_revision,
            runtime_config_snapshot_ref: worker_request.runtime_config_snapshot_ref.clone(),
            lease: worker_request.lease.clone(),
            payload: payload.clone(),
        };
        request
            .validate()
            .map_err(|error| a4n_error::AppError::InvalidState {
                current: format!("Agent Host command request 无效: {error}"),
                operation: "构造 Agent Host command request".into(),
            })?;
        let dispatcher = self.agent_host_dispatcher.read().await.clone();
        let Some(dispatcher) = dispatcher else {
            return Err(a4n_error::AppError::InvalidState {
                current: "当前 Host 未注册 Agent 动态命令 dispatch".into(),
                operation: format!("执行 Agent Host command {command}"),
            });
        };
        dispatcher(user_id, command, payload, request)
            .await
            .map_err(|error| a4n_error::AppError::InvalidState {
                current: error,
                operation: "执行 Agent 动态 Host command".into(),
            })
    }

    /// Authorizes a Host command at the durable lease boundary.
    pub async fn authorize_agent_host_command(
        &self,
        request: &WorkerEnvelope<AgentHostCommandPayload>,
    ) -> Result<i64, a4n_error::AppError> {
        self.agent_host_request(
            a4n_agent_runtime_contract::AgentHostRequest::AuthorizeCommand(request.clone()),
        )
        .await
    }

    pub(crate) async fn agent_host_request<T: serde::de::DeserializeOwned>(
        &self,
        input: a4n_agent_runtime_contract::AgentHostRequest,
    ) -> Result<T, a4n_error::AppError> {
        let payload = self.agent.host_application.request(input).await?;
        serde_json::from_value(payload).map_err(a4n_error::AppError::from)
    }

    pub(crate) async fn cancel_agent_run_tree(&self, run_id: i64) {
        self.agent_runtime_shared
            .cancel_agent_run_tree(run_id)
            .await;
    }

    pub(crate) async fn store_agent_runtime_snapshot(
        &self,
        run_id: i64,
        parent_run_id: Option<i64>,
        snapshot: crate::runtime_config::RuntimeConfigSnapshot,
    ) {
        self.agent_runtime_shared
            .store_agent_runtime_snapshot(run_id, parent_run_id, snapshot)
            .await;
    }

    pub(crate) async fn agent_runtime_snapshot(
        &self,
        run_id: i64,
    ) -> Option<crate::runtime_config::RuntimeConfigSnapshot> {
        self.agent_runtime_shared
            .agent_runtime_snapshot(run_id)
            .await
    }

    pub(crate) async fn remove_agent_runtime_snapshot_tree(&self, run_id: i64) {
        self.agent_runtime_shared
            .remove_agent_runtime_snapshot_tree(run_id)
            .await;
    }

    pub(crate) fn agent_thread_mutation_application(
        &self,
    ) -> &dyn a4n_api_contract::agent::AgentThreadMutationApplicationPort {
        self.agent.thread_mutation_application.as_ref()
    }

    pub(crate) fn agent_thread_read_application(
        &self,
    ) -> &dyn a4n_api_contract::agent::AgentThreadReadApplicationPort {
        self.agent.thread_read_application.as_ref()
    }

    pub(crate) fn agent_run_mutation_application(
        &self,
    ) -> &dyn a4n_api_contract::agent::AgentRunMutationApplicationPort {
        self.agent.run_mutation_application.as_ref()
    }

    pub(crate) fn agent_run_read_application(
        &self,
    ) -> &dyn a4n_api_contract::agent::AgentRunReadApplicationPort {
        self.agent.run_read_application.as_ref()
    }

    pub(crate) fn agent_delegation_application(
        &self,
    ) -> &dyn a4n_api_contract::agent::AgentDelegationApplicationPort {
        self.agent.delegation_application.as_ref()
    }

    pub(crate) fn agent_tool_read_application(
        &self,
    ) -> &dyn a4n_api_contract::agent::AgentToolReadApplicationPort {
        self.agent.tool_read_application.as_ref()
    }

    pub(crate) fn agent_skill_application(
        &self,
    ) -> &dyn a4n_api_contract::agent::AgentSkillApplicationPort {
        self.agent.skill_application.as_ref()
    }

    pub(crate) fn agent_event_read_application(
        &self,
    ) -> &dyn a4n_api_contract::agent::AgentEventReadApplicationPort {
        self.agent.event_read_application.as_ref()
    }

    pub(crate) fn agent_memory_read_application(
        &self,
    ) -> &dyn a4n_api_contract::agent::AgentMemoryReadApplicationPort {
        self.agent.memory_read_application.as_ref()
    }

    pub(crate) fn agent_memory_mutation_application(
        &self,
    ) -> &dyn a4n_api_contract::agent::AgentMemoryMutationApplicationPort {
        self.agent.memory_mutation_application.as_ref()
    }

    pub(crate) fn agent_approval_application(
        &self,
    ) -> &dyn a4n_api_contract::agent::AgentApprovalApplicationPort {
        self.agent.approval_application.as_ref()
    }

    pub(crate) fn agent_resource_access_application(
        &self,
    ) -> &dyn a4n_api_contract::agent::AgentResourceAccessApplicationPort {
        self.agent.resource_access_application.as_ref()
    }

    pub(crate) fn agent_external_task_wait_application(
        &self,
    ) -> &dyn a4n_agent_runtime_contract::AgentExternalTaskWaitApplicationPort {
        self.agent.external_task_wait_application.as_ref()
    }

    pub(crate) fn agent_generation_cancel_application(
        &self,
    ) -> &dyn a4n_agent_runtime_contract::AgentGenerationCancelApplicationPort {
        self.agent.generation_cancel_application.as_ref()
    }

    pub(crate) fn agent_workflow_cancel_application(
        &self,
    ) -> &dyn a4n_agent_runtime_contract::AgentWorkflowCancelApplicationPort {
        self.agent.workflow_cancel_application.as_ref()
    }

    pub(crate) fn agent_workflow_binding_application(
        &self,
    ) -> &dyn a4n_agent_runtime_contract::AgentWorkflowBindingApplicationPort {
        self.agent.workflow_binding_application.as_ref()
    }
}
