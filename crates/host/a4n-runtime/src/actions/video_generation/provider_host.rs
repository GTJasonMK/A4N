mod canvas;
mod chapter;
mod reference_media;
mod video_provider;

use a4n_domain::cost::{
    ModelCapability, ModelUsageMeter, ModelUsageRecordCompletion, ModelUsageRecordStart,
};
use a4n_error::AppError;
use a4n_provider_contract::VideoProviderConfig;
use a4n_provider_runtime_contract::ProviderTaskContext;
use a4n_queue::priority::{TaskKind as QueueTaskKind, TaskPriority};
use a4n_video::{ProviderImageInputTransport, VideoGenerationResult};
use a4n_video_host_contract::{
    ChapterVideoImageInput, ResolvedChapterVideoImageInputs, VideoGenerationProgressPort,
    VideoProviderRequestBody, VideoProviderRequestInput,
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::{
    AppState,
    actions::video_generation::{
        common::relay_video_sidecar_progress, video_sidecar_root_project_id,
    },
};
use a4n_video_sidecar_contract::VideoGenerationInput;

pub(crate) struct RuntimeVideoProviderHostPort<'state> {
    pub(crate) state: &'state AppState,
}

impl<'state> RuntimeVideoProviderHostPort<'state> {
    pub(crate) fn new(state: &'state AppState) -> Self {
        Self { state }
    }

    async fn resolve_config(
        &self,
        config_id: Option<i64>,
    ) -> Result<VideoProviderConfig, AppError> {
        super::config::resolve_provider_config(self.state, config_id).await
    }

    fn resolve_image_transport_setting(
        &self,
        backend: &str,
    ) -> Result<ProviderImageInputTransport, AppError> {
        super::config::resolve_image_transport(backend)
    }

    async fn provider_request_body(
        &self,
        mut input: VideoProviderRequestInput,
    ) -> Result<VideoProviderRequestBody, AppError> {
        self.assemble_video_prompt(input.project_id, &mut input.request)
            .await?;
        let root_project_id = video_sidecar_root_project_id(
            self.state.runtime_profile(),
            self.state.project_access_application(),
            input.project_id,
        )
        .await
        .map_err(host_error)?;
        super::preview::provider_request_body(self.state, input, root_project_id).await
    }

    async fn assemble_video_prompt(
        &self,
        project_id: i64,
        request: &mut VideoGenerationInput,
    ) -> Result<(), AppError> {
        request.prompt = a4n_api_contract::prompt::PromptRenderPort::render_prompt_for_call(
            self.state,
            "video_generation.provider",
            "video_generation_request",
            &std::collections::HashMap::from([("prompt".to_string(), json!(request.prompt))]),
            Some(project_id),
        )
        .await?;
        Ok(())
    }

    async fn submit_video(
        &self,
        mut input: VideoProviderRequestInput,
        workflow_run_id: Option<i64>,
        progress: Option<&mut dyn VideoGenerationProgressPort>,
    ) -> Result<VideoGenerationResult, AppError> {
        let root_project_id = video_sidecar_root_project_id(
            self.state.runtime_profile(),
            self.state.project_access_application(),
            input.project_id,
        )
        .await
        .map_err(host_error)?;
        self.assemble_video_prompt(input.project_id, &mut input.request)
            .await?;
        let duration_seconds = input.request.duration_secs.to_string();
        let request_json = match super::preview::provider_request_body(
            self.state,
            input.clone(),
            root_project_id,
        )
        .await
        {
            Ok(body) => Some(body.request),
            Err(error) => {
                tracing::warn!(backend = %input.config.backend, %error, "Could not capture video request snapshot");
                None
            }
        };
        let cost_record = self
            .state
            .provider_runtime()
            .start_model_usage(ModelUsageRecordStart {
                request_id: uuid::Uuid::new_v4().to_string(),
                user_id: Some(input.user_id),
                project_id: Some(input.project_id),
                root_project_id,
                workflow_run_id,
                generation_run_id: None,
                workflow: if workflow_run_id.is_some() {
                    "canvas_video_generation"
                } else {
                    "video_generation"
                }
                .to_string(),
                step_key: "provider_submit".to_string(),
                call_key: None,
                source: Some("video_generation".to_string()),
                capability: ModelCapability::Video,
                provider_config_id: Some(input.config.id),
                provider: Some(input.config.backend.clone()),
                model: Some(input.config.model.clone()),
                pricing: input.config.pricing.clone(),
                request_json,
            })
            .await
            .map_err(|error| host_error(error.to_string()))?;
        let (sidecar_progress_tx, sidecar_progress_rx) = progress
            .is_some()
            .then(tokio::sync::mpsc::unbounded_channel)
            .unzip();
        let provider_cancel = CancellationToken::new();
        let request = self
            .state
            .provider_runtime()
            .queue_run_tracked_with_context(
                QueueTaskKind::VideoGeneration,
                TaskPriority::Medium,
                ProviderTaskContext {
                    project_id: Some(input.project_id),
                    workflow_run_id,
                    task_scope: None,
                },
                provider_cancel.clone(),
                || async move {
                    crate::sidecar_clients::generate_video(
                        self.state.runtime_profile(),
                        self.state.capabilities().video.clone(),
                        self.state.data_dir(),
                        &input.config,
                        input.request,
                        input.provider_idempotency_key_sha256,
                        crate::sidecar_clients::SidecarWorkflowScope {
                            project_id: Some(input.project_id),
                            root_project_id,
                            workflow_run_id,
                        },
                        sidecar_progress_tx,
                    )
                    .await
                },
            );
        let result = if let Some((progress, receiver)) = progress.zip(sidecar_progress_rx) {
            let cancellation = progress.cancellation_handle();
            relay_video_sidecar_progress(progress, receiver, async {
                tokio::pin!(request);
                tokio::select! {
                    result = &mut request => result,
                    _ = cancellation.cancelled() => {
                        provider_cancel.cancel();
                        (&mut request).await
                    }
                }
            })
            .await
        } else {
            request.await
        };
        let status = if result.is_ok() {
            "completed"
        } else {
            "failed"
        };
        self.state
            .provider_runtime()
            .finish_model_usage(
                cost_record,
                ModelUsageRecordCompletion {
                    status: status.to_string(),
                    meter: ModelUsageMeter {
                        duration_seconds: Some(duration_seconds),
                        ..Default::default()
                    },
                    error_kind: result.as_ref().err().map(|_| "provider".to_string()),
                    error_message: result.as_ref().err().map(ToString::to_string),
                },
            )
            .await
            .map_err(|error| host_error(error.to_string()))?;
        result
    }

    async fn resolve_video_image_inputs(
        &self,
        input: ChapterVideoImageInput,
    ) -> Result<ResolvedChapterVideoImageInputs, AppError> {
        super::image_inputs::resolve_chapter_video_image_inputs(self.state, input).await
    }

    fn redacted_runtime_config_snapshot(&self) -> Option<Value> {
        crate::runtime_config::redacted_current_snapshot_value()
    }
}

pub(super) fn host_error(message: String) -> AppError {
    AppError::ConfigError(message)
}
