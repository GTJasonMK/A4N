use std::sync::Arc;

use a4n_provider_contract::VideoProviderConfig;
use a4n_video::{VideoGenerationRequest, VideoJobDeleteOutcome, VideoJobState, VideoJobStatus};
use a4n_video_client::VideoClient;
use serde_json::Value;

use super::super::super::{
    SidecarRequestContext, SidecarWorkflowScope, missing_sidecar_capability_message,
    response_payload, service_error_string, service_request_with_typed_context,
    sidecar_context_for_workflow_operation_with_root, typed_response_payload,
    typed_service_request_with_context_provider_secret_policy,
};
use super::super::contracts::{
    VideoDeleteOutput, VideoJobOutput, VideoPollPayload, VideoStatusOutput, video_config_params,
    video_generation_result, video_provider_preview_payload,
};

pub(crate) async fn preview_video_provider_request(
    client: Option<Arc<dyn VideoClient>>,
    config: &VideoProviderConfig,
    request: VideoGenerationRequest,
    user_id: i64,
    project_id: Option<i64>,
    root_project_id: Option<i64>,
) -> Result<Value, String> {
    let client = client.ok_or_else(|| missing_sidecar_capability_message("video"))?;
    let mut policy = a4n_service_protocol::SecretForwardingPolicy::deny_all();
    if request.media.artifacts().next().is_some() {
        let (_, url) =
            crate::sidecar_clients::service_manager::sidecar_service_and_url_for_capability(
                a4n_service_protocol::VIDEO_PROVIDER_CAPABILITY_VERSION,
            )?;
        if !a4n_service_manager::is_loopback_http_url(&url) {
            return Err("本地视频图片引用只能发送给本地 sidecar".into());
        }
        policy.scope = a4n_service_protocol::SecretMaterialScope::LocalSidecarOnly;
    }
    let payload = video_provider_preview_payload(config, request, project_id)?;
    let response = client
        .preview_request(service_request_with_typed_context(
            SidecarRequestContext::current_global()
                .with_user_id(Some(user_id))
                .with_project_scope(project_id, root_project_id)
                .with_secret_policy(policy),
            a4n_service_protocol::VIDEO_PROVIDER_CAPABILITY_VERSION,
            payload,
        )?)
        .await
        .map_err(service_error_string)?;
    response_payload(response, "video")
}

pub(super) async fn poll_video_via_sidecar(
    client: Arc<dyn VideoClient>,
    config: &VideoProviderConfig,
    job_id: &str,
    scope: SidecarWorkflowScope,
) -> Result<VideoJobState, String> {
    let params = video_config_params(config)?;
    config
        .identity
        .validate_api_key(config.api_key.as_deref())?;
    let api_key = params.api_key_encrypted.unwrap_or_default();
    let payload = VideoPollPayload {
        identity: config.identity.clone(),
        base_url: params.base_url,
        api_key,
        project_id: scope.project_id,
        job_id: job_id.to_string(),
    };
    let response = client
        .poll(typed_service_request_with_context_provider_secret_policy(
            sidecar_context_for_workflow_operation_with_root(scope, "video.poll")?
                .with_user_id(config.identity.owner_user_id),
            a4n_service_protocol::VIDEO_PROVIDER_CAPABILITY_VERSION,
            payload,
        )?)
        .await
        .map_err(service_error_string)?;
    typed_response_payload(response, "video").and_then(|output: VideoJobOutput| match output {
        VideoJobOutput::Pending => Ok(VideoJobState::Pending),
        VideoJobOutput::Running => Ok(VideoJobState::Running),
        VideoJobOutput::Completed { result } => {
            video_generation_result(result).map(VideoJobState::Completed)
        }
        VideoJobOutput::Failed { message } => Ok(VideoJobState::Failed(message)),
    })
}

pub(super) async fn video_status_via_sidecar(
    client: Arc<dyn VideoClient>,
    config: &VideoProviderConfig,
    job_id: &str,
    project_id: Option<i64>,
    root_project_id: Option<i64>,
) -> Result<VideoJobStatus, String> {
    let params = video_config_params(config)?;
    config
        .identity
        .validate_api_key(config.api_key.as_deref())?;
    let api_key = params.api_key_encrypted.unwrap_or_default();
    let payload = VideoPollPayload {
        identity: config.identity.clone(),
        base_url: params.base_url,
        api_key,
        project_id,
        job_id: job_id.to_string(),
    };
    let response = client
        .status(typed_service_request_with_context_provider_secret_policy(
            SidecarRequestContext::current_global()
                .with_project_scope(project_id, root_project_id)
                .with_user_id(config.identity.owner_user_id),
            a4n_service_protocol::VIDEO_PROVIDER_CAPABILITY_VERSION,
            payload,
        )?)
        .await
        .map_err(service_error_string)?;
    typed_response_payload(response, "video").map(|output: VideoStatusOutput| match output {
        VideoStatusOutput::Pending => VideoJobStatus::Pending,
        VideoStatusOutput::Running => VideoJobStatus::Running,
        VideoStatusOutput::Completed => VideoJobStatus::Completed,
        VideoStatusOutput::Failed { message } => VideoJobStatus::Failed(message),
        VideoStatusOutput::Cancelled => VideoJobStatus::Cancelled,
        VideoStatusOutput::NotFound => VideoJobStatus::NotFound,
    })
}

pub(super) async fn delete_video_via_sidecar(
    client: Arc<dyn VideoClient>,
    config: &VideoProviderConfig,
    job_id: &str,
    project_id: Option<i64>,
    root_project_id: Option<i64>,
) -> Result<VideoJobDeleteOutcome, String> {
    let params = video_config_params(config)?;
    config
        .identity
        .validate_api_key(config.api_key.as_deref())?;
    let api_key = params.api_key_encrypted.unwrap_or_default();
    let payload = VideoPollPayload {
        identity: config.identity.clone(),
        base_url: params.base_url,
        api_key,
        project_id,
        job_id: job_id.to_string(),
    };
    let response = client
        .delete(typed_service_request_with_context_provider_secret_policy(
            SidecarRequestContext::current_global()
                .with_project_scope(project_id, root_project_id)
                .with_user_id(config.identity.owner_user_id),
            a4n_service_protocol::VIDEO_PROVIDER_CAPABILITY_VERSION,
            payload,
        )?)
        .await
        .map_err(service_error_string)?;
    typed_response_payload(response, "video").map(|output: VideoDeleteOutput| match output {
        VideoDeleteOutput::Deleted => VideoJobDeleteOutcome::Deleted,
        VideoDeleteOutput::NotFound => VideoJobDeleteOutcome::NotFound,
    })
}
