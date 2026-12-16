use super::*;
use a4n_agent_runtime_contract::{
    AgentExternalTaskWaitReadInput, AgentGenerationCancelApplicationPort,
    AgentWorkflowCancelApplicationPort,
};

pub(super) async fn generation_cancel_candidate(
    State(state): State<HealthState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<Value>>,
) -> Response {
    service_command(
        &state,
        &headers,
        request,
        AGENT_GENERATION_CANCEL_READ_OPERATION,
        |app, payload| async move {
            let input: a4n_api_contract::generation_tasks::CancelGenerationTaskInput =
                decode_payload(payload)?;
            AgentGenerationCancelApplicationPort::generation_cancel_candidate(
                app.as_ref(),
                &input.task_id,
                input.attempt,
            )
            .await
        },
    )
    .await
}

pub(super) async fn workflow_cancel_candidate(
    State(state): State<HealthState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<Value>>,
) -> Response {
    service_command(
        &state,
        &headers,
        request,
        AGENT_WORKFLOW_CANCEL_READ_OPERATION,
        |app, payload| async move {
            app.workflow_cancel_candidate(decode_payload(payload)?)
                .await
        },
    )
    .await
}

pub(super) async fn external_task_wait(
    State(state): State<HealthState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<Value>>,
) -> Response {
    service_command(
        &state,
        &headers,
        request,
        AGENT_EXTERNAL_TASK_WAIT_READ_OPERATION,
        |app, payload| async move {
            let input: AgentExternalTaskWaitReadInput = decode_payload(payload)?;
            app.external_task_wait(input.run_id, input.execution_id)
                .await
        },
    )
    .await
}
