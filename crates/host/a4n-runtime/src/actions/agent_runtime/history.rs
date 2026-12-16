use super::*;
use a4n_agent_runtime_contract::{AgentHostRequest, AgentWorkerClaimRequest, AgentWorkerRunWire};

pub async fn claim_agent_worker_request(
    state: &AppState,
    worker_id: &str,
) -> Result<Option<WorkerEnvelope<AgentRunPayload>>, AppError> {
    if worker_id.trim().is_empty() {
        return Err(AppError::InvalidArgument("Agent worker_id 不能为空".into()));
    }
    if state.host_startup_completed.get().is_none() {
        return Ok(None);
    }
    let _admission = state.lock_agent_admission().await;
    if !crate::actions::package::package_execution_enabled(state, PackageId::Agent).await? {
        return Ok(None);
    }
    let claimed: Option<AgentWorkerRunWire> = state
        .agent_host_request(AgentHostRequest::Claim(AgentWorkerClaimRequest {
            worker_id: worker_id.into(),
        }))
        .await?;
    let Some(claimed) = claimed.map(AgentWorkerRun::from_wire).transpose()? else {
        return Ok(None);
    };
    let mut runtime_snapshot = state.agent_runtime_snapshot(claimed.run.id).await;
    if runtime_snapshot.is_none()
        && let Some(parent_id) = claimed.run.parent_run_id
    {
        // Delegations inherit their parent's admitted configuration, including
        // a revision queued by the user while the execution worker was idle.
        runtime_snapshot = state.agent_runtime_snapshot(parent_id).await;
    }
    match worker_request_for_claimed_run(&claimed, worker_id, runtime_snapshot) {
        Ok(request) => Ok(Some(request)),
        Err(error) => {
            state
                .agent_host_request::<()>(AgentHostRequest::FailClaim {
                    run: claimed.to_wire(),
                    error: error.to_string(),
                })
                .await
                .map_err(|failure| {
                    AppError::Internal(anyhow::anyhow!(
                        "{error}; 保存 Agent 领取失败状态失败: {failure}"
                    ))
                })?;
            Err(error)
        }
    }
}

pub async fn load_agent_run_context(
    state: &AppState,
    request: &WorkerEnvelope<AgentRunPayload>,
) -> Result<AgentWorkerRunContextWire, AppError> {
    a4n_agent_runtime_contract::validate_agent_run(request).map_err(|error| {
        AppError::InvalidArgument(format!("Agent worker request 无效: {error}"))
    })?;
    let mut context: AgentWorkerRunContextWire = state
        .agent_host_request(AgentHostRequest::LoadContext(
            request.payload.worker_run.clone(),
        ))
        .await?;
    let snapshot = request
        .payload
        .runtime_config_snapshot
        .clone()
        .map(serde_json::from_value)
        .transpose()?;
    crate::runtime_config::request_scope(context.owner_user_id, snapshot, async {
        let variables = std::collections::HashMap::from([
            ("profile_id".into(), json!(context.profile_id)),
            (
                "delegated".into(),
                json!(context.run.parent_run_id.is_some()),
            ),
        ]);
        for (name, call_key) in [
            ("agent_method", "agent.runtime"),
            ("agent_context_summary", "agent.context_summary"),
        ] {
            let definition = a4n_api_contract::prompt::PromptRenderPort::render_request_definition(
                state,
                call_key,
                name,
                &variables,
                context.scope.project_id,
            )
            .await?;
            context.prompt_definitions.insert(name.into(), definition);
        }
        Ok(context)
    })
    .await
}

pub async fn mark_agent_worker_recovery_required(
    state: &AppState,
    request: &AgentWorkerRecoveryRequest,
) -> Result<(), AppError> {
    request
        .validate()
        .map_err(|error| AppError::InvalidArgument(format!("Agent recovery 无效: {error}")))?;
    state
        .agent_host_request::<()>(AgentHostRequest::Recover(request.clone()))
        .await?;
    state.cancel_agent_run_tree(request.run_id).await;
    state
        .remove_agent_runtime_snapshot_tree(request.run_id)
        .await;
    Ok(())
}

pub async fn fail_agent_worker_run(
    state: &AppState,
    request: &AgentWorkerFailureRequest,
) -> Result<(), AppError> {
    request
        .validate()
        .map_err(|error| AppError::InvalidArgument(format!("Agent failure 无效: {error}")))?;
    state
        .agent_host_request::<()>(AgentHostRequest::Fail(request.clone()))
        .await?;
    state.cancel_agent_run_tree(request.run_id).await;
    state
        .remove_agent_runtime_snapshot_tree(request.run_id)
        .await;
    Ok(())
}

pub async fn complete_agent_worker_run(
    state: &AppState,
    request: &AgentWorkerCompletionRequest,
) -> Result<AgentWorkerCompletionSnapshotWire, AppError> {
    request
        .validate()
        .map_err(|error| AppError::InvalidArgument(format!("Agent completion 无效: {error}")))?;
    let receipt: AgentWorkerCompletionSnapshotWire = state
        .agent_host_request(AgentHostRequest::Complete(request.clone()))
        .await?;
    if receipt.completed {
        state
            .remove_agent_runtime_snapshot_tree(request.run_id)
            .await;
    }
    Ok(receipt)
}

pub async fn authorize_agent_host_command(
    state: &AppState,
    request: &WorkerEnvelope<a4n_agent_runtime_contract::AgentHostCommandPayload>,
) -> Result<i64, AppError> {
    state.authorize_agent_host_command(request).await
}

pub async fn agent_package_execution_enabled(state: &AppState) -> Result<bool, AppError> {
    crate::actions::package::package_execution_enabled(state, PackageId::Agent).await
}
