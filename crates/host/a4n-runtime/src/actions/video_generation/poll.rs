use super::{GeneratedVideoSummary, provider_host::RuntimeVideoProviderHostPort};
use crate::AppState;

pub async fn poll_video_job(
    state: &AppState,
    user_id: i64,
    video_id: i64,
) -> Result<GeneratedVideoSummary, String> {
    let host_port = RuntimeVideoProviderHostPort::new(state);
    state
        .video_provider_execution()
        .poll_provider_job(user_id, video_id, &host_port)
        .await
        .map_err(crate::actions::app_error_message)
}
