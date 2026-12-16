use super::*;

#[derive(Clone)]
pub(crate) struct RuntimeAgentToolExecutor {
    state: AgentRuntimeState,
    pub(crate) worker_request: WorkerEnvelope<AgentRunPayload>,
}

impl RuntimeAgentToolExecutor {
    pub(crate) fn new(
        state: AgentRuntimeState,
        worker_request: WorkerEnvelope<AgentRunPayload>,
    ) -> Self {
        Self {
            state,
            worker_request,
        }
    }

    /// Execute a validated Agent tool through the owning Host.
    pub(crate) async fn execute(
        &self,
        claimed: &AgentWorkerRun,
        context: &AgentRunContext,
        name: &str,
        arguments: Value,
        approved_write: bool,
        execution: Option<&AgentExecutionSnapshot>,
    ) -> Result<Value, AppError> {
        let descriptor = tool_descriptor(name)?;
        ensure_agent_scope_allows_tool(&context.scope, name)?;
        ensure_argument_scope(&context.scope, &descriptor, &arguments)?;
        ensure_argument_resource_scope(
            self.state.host(),
            context.owner_user_id,
            &context.scope,
            &arguments,
        )
        .await?;
        if a4n_api_contract::agent::agent_tool_requires_user_approval(name, &descriptor.effect)
            && !approved_write
        {
            return Err(AppError::Forbidden(format!(
                "Agent 工具 {name} 是写操作，必须先获得用户审批"
            )));
        }
        if task_wait::is_wait(name) {
            let execution = execution.ok_or_else(|| AppError::InvalidState {
                current: format!("Agent wait 工具 {name} 缺少 durable execution"),
                operation: "读取 Agent 外部任务等待".into(),
            })?;
            let snapshot = self.state.agent_runtime_snapshot(claimed.run.id).await;
            return self
                .state
                .host()
                .read_external_task_wait(
                    &AgentWorkerExternalTaskWaitSnapshotWire {
                        run_id: claimed.run.id,
                        owner_user_id: context.owner_user_id,
                        scope: context.scope.clone(),
                        execution_id: execution.id,
                        tool_name: Some(name.to_string()),
                        arguments_json: Some(arguments),
                        duration_exhausted: false,
                    },
                    snapshot.as_ref(),
                )
                .await;
        }
        match name {
            "search_agent_tools" => {
                let mut input = parse_arguments::<SearchAgentToolsInput>(arguments, name)?;
                a4n_api_contract::agent::scope_agent_tool_search(&context.profile_id, &mut input);
                serde_json::to_value(
                    self.state
                        .host()
                        .search_agent_tools(&AgentWorkerToolSearchRequest { input })
                        .await?,
                )
                .map_err(AppError::from)
            }
            "search_agent_skills" => serde_json::to_value(
                self.state
                    .search_agent_skills(
                        claimed,
                        parse_arguments::<SearchAgentSkillsInput>(arguments, name)?,
                    )
                    .await?,
            )
            .map_err(AppError::from),
            "load_agent_skill" => serde_json::to_value(
                self.state
                    .load_agent_skill(
                        claimed,
                        parse_arguments::<LoadAgentSkillInput>(arguments, name)?,
                    )
                    .await?,
            )
            .map_err(AppError::from),
            "describe_agent_tool" => {
                let input = parse_arguments::<DescribeAgentToolInput>(arguments, name)?;
                ensure_agent_scope_allows_tool(&context.scope, &input.name)?;
                serde_json::to_value(
                    self.state
                        .host()
                        .describe_agent_tool(&AgentWorkerToolDescribeRequest { input })
                        .await?,
                )
                .map_err(AppError::from)
            }
            "read_agent_memory" => {
                let input = parse_arguments::<a4n_api_contract::agent::ReadAgentMemoryInput>(
                    arguments, name,
                )?;
                serde_json::to_value(self.state.read_agent_memory(claimed, input).await?)
                    .map_err(AppError::from)
            }
            "read_agent_history" => {
                let input = parse_arguments::<a4n_api_contract::agent::ReadAgentHistoryInput>(
                    arguments, name,
                )?;
                serde_json::to_value(self.state.read_agent_history(claimed, input).await?)
                    .map_err(AppError::from)
            }
            "read_agent_execution_result" => {
                let input = parse_arguments::<
                    a4n_api_contract::agent::ReadAgentExecutionResultInput,
                >(arguments, name)?;
                serde_json::to_value(
                    self.state
                        .read_agent_execution_result(claimed, input)
                        .await?,
                )
                .map_err(AppError::from)
            }
            // Durable child creation is handled by execute_tool_call.
            "delegate" => unreachable!("delegate handled by Agent worker"),
            "review_agent_delegation" => {
                let input = parse_arguments::<
                    HostInput<a4n_api_contract::agent::ReviewAgentDelegationInput>,
                >(arguments, name)?
                .input;
                serde_json::to_value(
                    self.state
                        .review_agent_delegation(
                            &self.worker_request,
                            context.owner_user_id,
                            Some(context.run.id),
                            input,
                        )
                        .await?,
                )
                .map_err(AppError::from)
            }
            _ => {
                self.state
                    .dispatch_agent_host_command(
                        context.owner_user_id,
                        &context.scope,
                        name.to_string(),
                        arguments,
                        &self.worker_request,
                        execution.map(|execution| execution.id),
                    )
                    .await
            }
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct HostInput<T> {
    input: T,
}

async fn ensure_argument_resource_scope(
    host: &dyn AgentRuntimeHost,
    user_id: i64,
    scope: &AgentScope,
    arguments: &Value,
) -> Result<(), AppError> {
    let Some(project_id) = scope.project_id else {
        return Ok(());
    };
    // Chapter-only commands still need a repository check against the bound project.
    let mut chapter_ids = Vec::new();
    let mut project_ids = Vec::new();
    let mut source_chapter_ids = Vec::new();
    collect_argument_chapter_targets(arguments, &mut chapter_ids, &mut source_chapter_ids);
    collect_scope_ids(arguments, &mut project_ids, &mut Vec::new());
    if chapter_ids.is_empty() && source_chapter_ids.is_empty() {
        return Ok(());
    }
    for requested_project in project_ids {
        ensure_project_scope(scope, requested_project)?;
    }
    host.verify_agent_chapters(&AgentWorkerChapterScopeRequest {
        user_id,
        project_id,
        chapter_ids,
        source_chapter_ids,
    })
    .await
}

pub(crate) async fn ensure_agent_package_enabled(
    state: &AgentRuntimeState,
) -> Result<(), AppError> {
    if state.host().package_execution_enabled().await? {
        Ok(())
    } else {
        Err(AppError::Forbidden("Agent package 当前不可用".into()))
    }
}
