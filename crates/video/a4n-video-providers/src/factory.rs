use a4n_domain::ProviderError as AppError;

use super::chat::ChatCompletionsVideoProvider;
use super::cliproxy_openai::CliProxyOpenAiVideoProvider;
use super::gemini_veo::GeminiVeoVideoProvider;
use super::http::HttpVideoProvider;
use super::native::{NativeVideoProtocol, NativeVideoProvider};
use super::newapi::NewApiVideoProvider;
use super::seedance2::Seedance2VideoProvider;
use a4n_video_provider_contract::{
    ARK_VIDEO_BACKEND, CLIPROXY_OPENAI_VIDEO_BACKEND, DASHSCOPE_VIDEO_BACKEND,
    GEMINI_VEO_VIDEO_BACKEND, NEWAPI_VIDEO_BACKEND, OPENAI_CHAT_VIDEO_BACKEND,
    OPENAI_COMPATIBLE_VIDEO_BACKEND, SEEDANCE2_VIDEO_BACKEND, VERTEX_VEO_VIDEO_BACKEND,
    VideoProvider,
};
use a4n_video_sidecar_contract::{
    VideoGenerationInput, VideoMediaSource, validate_video_image_artifact,
};
use serde_json::Value;

pub fn pick_video_provider(
    identity: &a4n_domain::provider_access::ProviderExecutionIdentity,
    base_url: &str,
    api_key: &str,
) -> Result<Box<dyn VideoProvider>, AppError> {
    identity
        .validate_for(a4n_domain::provider_access::ModelModality::Video)
        .map_err(AppError::Configuration)?;
    identity
        .validate_api_key(Some(api_key))
        .map_err(AppError::Configuration)?;
    let backend = identity.adapter.backend_id();
    let client = a4n_provider_http::ProviderHttpClient::new(identity, base_url, 300, 20, false)?;
    let inner: Result<Box<dyn VideoProvider>, AppError> = match backend {
        OPENAI_COMPATIBLE_VIDEO_BACKEND => {
            Ok(Box::new(HttpVideoProvider::new(base_url, api_key, client)))
        }
        NEWAPI_VIDEO_BACKEND => Ok(Box::new(NewApiVideoProvider::new(
            base_url, api_key, client,
        ))),
        GEMINI_VEO_VIDEO_BACKEND => Ok(Box::new(GeminiVeoVideoProvider::new(
            base_url, api_key, client,
        ))),
        SEEDANCE2_VIDEO_BACKEND => Ok(Box::new(Seedance2VideoProvider::new(
            base_url, api_key, client,
        ))),
        ARK_VIDEO_BACKEND => Ok(Box::new(NativeVideoProvider::new(
            NativeVideoProtocol::Ark,
            base_url,
            api_key,
            client,
        )?)),
        DASHSCOPE_VIDEO_BACKEND => Ok(Box::new(NativeVideoProvider::new(
            NativeVideoProtocol::Dashscope,
            base_url,
            api_key,
            client,
        )?)),
        VERTEX_VEO_VIDEO_BACKEND => Ok(Box::new(NativeVideoProvider::new(
            NativeVideoProtocol::Vertex,
            base_url,
            api_key,
            client,
        )?)),
        CLIPROXY_OPENAI_VIDEO_BACKEND => Ok(Box::new(CliProxyOpenAiVideoProvider::new(
            base_url, api_key, client,
        ))),
        OPENAI_CHAT_VIDEO_BACKEND => Ok(Box::new(ChatCompletionsVideoProvider::new(
            base_url, api_key, client,
        )?)),
        _ => Err(AppError::Internal(format!("未知视频 backend={backend}"))),
    };
    Ok(Box::new(ValidatedVideoProvider {
        identity: identity.clone(),
        inner: inner?,
    }))
}

struct ValidatedVideoProvider {
    identity: a4n_domain::provider_access::ProviderExecutionIdentity,
    inner: Box<dyn VideoProvider>,
}

#[async_trait::async_trait]
impl VideoProvider for ValidatedVideoProvider {
    async fn generate(
        &self,
        request: a4n_video_sidecar_contract::VideoGenerationRequest,
        key: Option<&str>,
    ) -> Result<a4n_video_provider_contract::VideoGenerationResult, AppError> {
        self.identity
            .validate_video(
                request.duration_secs,
                request.media.reference_images().len(),
                request.media.last_frame().is_some(),
            )
            .map_err(AppError::InvalidArgument)?;
        a4n_video_provider_contract::validate_video_provider_request(
            self.identity.adapter.backend_id(),
            &request,
        )
        .map_err(AppError::InvalidArgument)?;
        self.inner.generate(request, key).await
    }
    async fn poll(
        &self,
        job_id: &str,
    ) -> Result<a4n_video_provider_contract::VideoJobState, AppError> {
        validate_job_id(job_id)?;
        self.inner.poll(job_id).await
    }
    async fn status(
        &self,
        job_id: &str,
    ) -> Result<a4n_video_provider_contract::VideoJobStatus, AppError> {
        validate_job_id(job_id)?;
        self.inner.status(job_id).await
    }
    async fn delete(
        &self,
        job_id: &str,
    ) -> Result<a4n_video_provider_contract::VideoJobDeleteOutcome, AppError> {
        validate_job_id(job_id)?;
        self.inner.delete(job_id).await
    }
}

fn validate_job_id(job_id: &str) -> Result<(), AppError> {
    if job_id.trim().is_empty() {
        return Err(AppError::InvalidArgument("视频 job_id 不能为空".into()));
    }
    Ok(())
}

pub fn video_provider_request_body_preview(
    backend: &str,
    base_url: &str,
    request: &VideoGenerationInput,
) -> Result<Value, AppError> {
    request
        .media
        .validate_artifacts()
        .map_err(AppError::InvalidArgument)?;
    let request = request
        .clone()
        .try_map_images(|source| -> Result<String, AppError> {
            match source {
                VideoMediaSource::Url { url } => Ok(url),
                VideoMediaSource::Artifact { artifact } => {
                    validate_video_image_artifact(&artifact).map_err(AppError::InvalidArgument)?;
                    Ok(format!(
                        "https://example.invalid/a4n-media/preview/{}",
                        artifact.artifact_id
                    ))
                }
            }
        })?;
    let request = &request;
    a4n_video_provider_contract::validate_video_provider_request(backend, request)
        .map_err(AppError::InvalidArgument)?;
    match backend {
        OPENAI_COMPATIBLE_VIDEO_BACKEND => Ok(HttpVideoProvider::request_body(request)),
        NEWAPI_VIDEO_BACKEND => NewApiVideoProvider::request_body(request),
        GEMINI_VEO_VIDEO_BACKEND => GeminiVeoVideoProvider::request_body_preview(request),
        SEEDANCE2_VIDEO_BACKEND => Seedance2VideoProvider::request_body(request),
        ARK_VIDEO_BACKEND => {
            NativeVideoProvider::request_body_preview(NativeVideoProtocol::Ark, request)
        }
        DASHSCOPE_VIDEO_BACKEND => {
            NativeVideoProvider::request_body_preview(NativeVideoProtocol::Dashscope, request)
        }
        VERTEX_VEO_VIDEO_BACKEND => {
            NativeVideoProvider::request_body_preview(NativeVideoProtocol::Vertex, request)
        }
        CLIPROXY_OPENAI_VIDEO_BACKEND => {
            CliProxyOpenAiVideoProvider::request_body_preview_for_base_url(request, base_url)
        }
        OPENAI_CHAT_VIDEO_BACKEND => {
            Ok(ChatCompletionsVideoProvider::request_body_preview(request))
        }
        other => Err(AppError::InvalidArgument(format!(
            "未知视频生成后端: {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use a4n_video_provider_contract::VIDEO_PROVIDER_CAPABILITIES;
    use a4n_video_sidecar_contract::{
        VideoGenerationInput as VideoGenerationRequest, VideoMediaInput,
    };

    #[test]
    fn accepts_canonical_video_backends() {
        let request = VideoGenerationRequest {
            prompt: "test".into(),
            negative_prompt: None,
            width: 1280,
            height: 720,
            duration_secs: 5,
            fps: 24,
            model: "video-model".into(),
            media: VideoMediaInput::None,
        };
        for backend in VIDEO_PROVIDER_CAPABILITIES {
            let mut preview_request = request.clone();
            if backend.backend == SEEDANCE2_VIDEO_BACKEND {
                preview_request.media = VideoMediaInput::References {
                    images: vec!["data:image/png;base64,AA==".into()],
                    videos: Vec::new(),
                    audio: Vec::new(),
                };
            }
            assert!(
                pick_video_provider(
                    &a4n_test_support::provider_http::provider_identity(
                        backend.backend,
                        "http://localhost:3000"
                    ),
                    "http://localhost:3000",
                    "test-key"
                )
                .is_ok(),
                "backend should be accepted: {}",
                backend.backend
            );
            assert!(
                video_provider_request_body_preview(
                    backend.backend,
                    "http://localhost:3000/v1",
                    &preview_request,
                )
                .is_ok(),
                "backend request preview should be available: {}",
                backend.backend
            );
        }
    }

    #[test]
    fn rejects_non_video_adapter() {
        assert!(
            pick_video_provider(
                &a4n_test_support::provider_http::provider_identity(
                    "openai",
                    "http://localhost:3000"
                ),
                "http://localhost:3000",
                "test-key",
            )
            .is_err()
        );
        assert!(
            video_provider_request_body_preview(
                "unsupported-video-backend",
                "http://localhost:3000",
                &VideoGenerationRequest {
                    prompt: "test".into(),
                    negative_prompt: None,
                    width: 1280,
                    height: 720,
                    duration_secs: 5,
                    fps: 24,
                    model: "video-model".into(),
                    media: VideoMediaInput::None,
                },
            )
            .is_err()
        );
    }

    #[test]
    fn chat_video_backend_requires_base_url() {
        assert!(
            pick_video_provider(
                &a4n_test_support::provider_http::provider_identity("openai-chat-video", ""),
                "",
                "test-key"
            )
            .is_err()
        );
    }

    #[test]
    fn chat_video_backend_requires_api_key() {
        assert!(
            pick_video_provider(
                &a4n_test_support::provider_http::provider_identity(
                    "openai-chat-video",
                    "http://localhost:3000"
                ),
                "http://localhost:3000",
                ""
            )
            .is_err()
        );
    }
}
