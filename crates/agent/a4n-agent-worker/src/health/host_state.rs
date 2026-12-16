use super::*;
use a4n_agent_runtime_contract::{
    AGENT_HOST_STATE_OPERATION, AgentEditorClaimApplicationPort,
    AgentEditorResponseApplicationPort, AgentHostRequest, AgentWorkerApprovalApplicationPort,
    AgentWorkerBudgetApplicationPort, AgentWorkerBudgetSnapshotWire,
    AgentWorkerClaimApplicationPort, AgentWorkerCompletionApplicationPort,
    AgentWorkerContextApplicationPort, AgentWorkerExecutionApplicationPort,
    AgentWorkerFailureApplicationPort, AgentWorkerMessageOperation,
    AgentWorkerMessageRequestApplicationPort, AgentWorkerRecoveryApplicationPort, AgentWorkerRun,
};
use a4n_api_contract::agent::AgentResourceAccessApplicationPort;

pub(super) async fn request(
    State(state): State<HealthState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<Value>>,
) -> Response {
    service_command(
        &state,
        &headers,
        request,
        AGENT_HOST_STATE_OPERATION,
        |app, payload| async move { execute(&app, decode_payload(payload)?).await },
    )
    .await
}

async fn execute(app: &AgentApplication, input: AgentHostRequest) -> Result<Value, AppError> {
    let result = match input {
        AgentHostRequest::Claim(input) => {
            input
                .validate()
                .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
            let run = app.claim_worker_run(&input.worker_id).await?;
            serde_json::to_value(run.map(|run| run.to_wire()))
        }
        AgentHostRequest::LoadContext(run) => {
            let run = AgentWorkerRun::from_wire(run)?;
            serde_json::to_value(app.load_run_context(&run).await?.to_wire())
        }
        AgentHostRequest::AuthorizeCommand(request) => {
            serde_json::to_value(app.authorize_worker_host_command(&request).await?)
        }
        AgentHostRequest::VerifyChapters(input) => {
            input
                .validate()
                .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
            app.verify_chapters_in_project(
                input.user_id,
                input.project_id,
                &input.chapter_ids,
                &input.source_chapter_ids,
            )
            .await?;
            return Ok(Value::Null);
        }
        AgentHostRequest::FailClaim { run, error } => {
            app.fail_child_run(&AgentWorkerRun::from_wire(run)?, error)
                .await?;
            return Ok(Value::Null);
        }
        AgentHostRequest::Fail(input) => {
            app.fail_worker_run(&input).await?;
            return Ok(Value::Null);
        }
        AgentHostRequest::Recover(input) => {
            app.mark_recovery_required_request(&input).await?;
            return Ok(Value::Null);
        }
        AgentHostRequest::Complete(input) => {
            serde_json::to_value(app.complete_worker_run_request(&input).await?)
        }
        AgentHostRequest::ClaimEditor { user_id, input } => {
            let (run, request) = app.claim_editor_request(user_id, &input).await?;
            serde_json::to_value((run.to_wire(), request))
        }
        AgentHostRequest::EditorApproval {
            thread_id,
            execution_id,
        } => serde_json::to_value(app.approved_execution(thread_id, execution_id).await?),
        AgentHostRequest::EditorBudget(input) => serde_json::to_value(
            AgentWorkerBudgetSnapshotWire::from(app.worker_budget_snapshot_request(&input).await?),
        ),
        AgentHostRequest::UpdateEditorExecution(input) => {
            app.update_worker_execution_request(&input).await?;
            return Ok(Value::Null);
        }
        AgentHostRequest::AppendEditorObservation(input) => {
            if !matches!(
                input.operation,
                AgentWorkerMessageOperation::AppendTool { .. }
            ) {
                return Err(AppError::InvalidArgument("编辑器结果必须是工具观察".into()));
            }
            app.apply_message_request(&input).await?;
            return Ok(Value::Null);
        }
        AgentHostRequest::RequeueEditor(run) => {
            app.requeue_after_external_response(&AgentWorkerRun::from_wire(run)?)
                .await?;
            return Ok(Value::Null);
        }
        AgentHostRequest::RecoverEditor { run, reason } => {
            app.mark_recovery_required(&AgentWorkerRun::from_wire(run)?, reason)
                .await?;
            return Ok(Value::Null);
        }
    };
    result.map_err(AppError::from)
}
