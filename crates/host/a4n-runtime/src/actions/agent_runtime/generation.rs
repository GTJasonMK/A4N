use a4n_agent_runtime_contract::AgentGenerationBindInput;
use a4n_api_contract::generation_tasks::{GenerationTaskStart, GenerationTaskStartError};
use a4n_domain::agent::AgentWorkflowOrigin;

use crate::AppState;

pub(crate) async fn bind_generation_before_dispatch(
    state: &AppState,
    start: &GenerationTaskStart,
    origin: Option<&AgentWorkflowOrigin>,
) -> Result<(), GenerationTaskStartError> {
    let Some(origin) = origin else {
        return Ok(());
    };
    let input = AgentGenerationBindInput {
        origin: origin.clone(),
        task_id: start.handle.task_id.clone(),
        attempt: start.handle.attempt,
    };
    if let Err(error) = state
        .agent_generation_binding_application()
        .bind_owned_generation(input)
        .await
    {
        if start.created {
            let task = a4n_domain::generation::GenerationLifecycleTask {
                task_id: start.handle.task_id.clone(),
                attempt: start.handle.attempt,
                status: "reserved".into(),
            };
            if let Err(cleanup) = state
                .generation_lifecycle_application()
                .interrupt_generation_destructive_task(
                    &task,
                    a4n_service_protocol::InterruptionReason::SessionOwnerLost,
                    format!("Agent 生成任务绑定失败，未派发: {error}"),
                )
                .await
            {
                return Err(GenerationTaskStartError::new(
                    "generation_agent_binding_failed",
                    format!("{error}；停止未派发的生成任务失败: {cleanup}"),
                    false,
                ));
            }
        }
        return Err(GenerationTaskStartError::new(
            "generation_agent_binding_failed",
            error.to_string(),
            false,
        ));
    }
    Ok(())
}
