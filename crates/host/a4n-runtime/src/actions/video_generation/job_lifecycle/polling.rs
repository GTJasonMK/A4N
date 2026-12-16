use a4n_error::AppError;
use a4n_provider_contract::VideoProviderConfig;
use a4n_provider_runtime_contract::ProviderTaskContext;
use a4n_queue::priority::{TaskKind as QueueTaskKind, TaskPriority};
use a4n_video::VideoJobState;
use tokio_util::sync::CancellationToken;

use crate::AppState;

pub(in crate::actions) async fn poll_provider_job(
    state: &AppState,
    cfg: &VideoProviderConfig,
    context: ProviderTaskContext,
    root_project_id: Option<i64>,
    job_id: &str,
    cancel_token: CancellationToken,
) -> Result<VideoJobState, String> {
    let scope = crate::sidecar_clients::SidecarWorkflowScope {
        project_id: context.project_id,
        root_project_id,
        workflow_run_id: context.workflow_run_id,
    };
    state
        .provider_runtime()
        .queue_run_tracked_with_context(
            QueueTaskKind::VideoPoll,
            TaskPriority::Low,
            context,
            cancel_token,
            || async {
                crate::sidecar_clients::poll_video(
                    state.runtime_profile(),
                    state.capabilities().video.clone(),
                    cfg,
                    job_id,
                    scope,
                )
                .await
                .map_err(|error| AppError::Internal(anyhow::anyhow!(error)))
            },
        )
        .await
        .map_err(|error| error.to_string())
}
