use a4n_api_contract::generation_tasks::{GenerationTaskHandle, GenerationTaskStartError};
use a4n_api_contract::image_generation::StartImageGenerationInput;

use crate::{AppState, actions::image_generation::host_port::RuntimeImageGenerationHostPort};

pub async fn start_image_generation_typed(
    state: &AppState,
    user_id: i64,
    input: StartImageGenerationInput,
) -> Result<GenerationTaskHandle, GenerationTaskStartError> {
    start_image_generation_with_origin(state, user_id, input, None).await
}

pub(crate) async fn start_image_generation_with_origin(
    state: &AppState,
    user_id: i64,
    input: StartImageGenerationInput,
    origin: Option<&a4n_domain::agent::AgentWorkflowOrigin>,
) -> Result<GenerationTaskHandle, GenerationTaskStartError> {
    let start = state
        .image_generation_task_application()
        .start_task(
            user_id,
            &input,
            origin.map(|_| a4n_api_contract::package::PackageId::Agent),
            state.manga_record_application(),
        )
        .await?;
    crate::actions::agent_runtime::bind_generation_before_dispatch(state, &start, origin).await?;
    if !start.should_run {
        return Ok(start.handle);
    }

    let worker_state = state.clone();
    state.spawn_image_generation_execution(
        start.handle.clone(),
        "image_generation",
        move |handle| async move {
            let host_port = RuntimeImageGenerationHostPort::new(&worker_state);
            worker_state
                .image_generation_task_application()
                .run_task(
                    user_id,
                    input,
                    handle,
                    &host_port,
                    worker_state.manga_record_application(),
                )
                .await
        },
    );
    Ok(start.handle)
}
