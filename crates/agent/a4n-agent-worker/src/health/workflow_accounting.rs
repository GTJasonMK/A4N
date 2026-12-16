use super::*;
use a4n_agent_runtime_contract::*;

pub(super) async fn bind_workflow(
    State(state): State<HealthState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<Value>>,
) -> Response {
    service_command(
        &state,
        &headers,
        request,
        AGENT_WORKFLOW_BIND_OPERATION,
        |app, payload| async move {
            let input: AgentWorkflowBindInput = decode_payload(payload)?;
            app.bind_owned_workflow(&input.origin, input.workflow_run_id)
                .await
        },
    )
    .await
}

pub(super) async fn record_node(
    State(state): State<HealthState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<Value>>,
) -> Response {
    service_command(
        &state,
        &headers,
        request,
        AGENT_WORKFLOW_NODE_OPERATION,
        |app, payload| async move { app.record_node(decode_payload(payload)?).await },
    )
    .await
}

pub(super) async fn prepare_model(
    State(state): State<HealthState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<Value>>,
) -> Response {
    service_command(
        &state,
        &headers,
        request,
        AGENT_MODEL_PREPARE_OPERATION,
        |app, payload| async move { app.prepare_model(decode_payload(payload)?).await },
    )
    .await
}

pub(super) async fn record_model(
    State(state): State<HealthState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<Value>>,
) -> Response {
    service_command(
        &state,
        &headers,
        request,
        AGENT_MODEL_RECORD_OPERATION,
        |app, payload| async move { app.record_model(decode_payload(payload)?).await },
    )
    .await
}
