use super::*;
use a4n_agent_runtime_contract::{
    AGENT_GENERATION_BIND_OPERATION, AgentGenerationBindingApplicationPort,
};

pub(super) async fn bind_generation(
    State(state): State<HealthState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<Value>>,
) -> Response {
    service_command(
        &state,
        &headers,
        request,
        AGENT_GENERATION_BIND_OPERATION,
        |app, payload| async move { app.bind_owned_generation(decode_payload(payload)?).await },
    )
    .await
}
