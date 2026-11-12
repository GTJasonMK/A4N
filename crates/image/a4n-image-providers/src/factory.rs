use super::chat::ChatCompletionsImageProvider;
use super::cliproxy::CliProxyImageProvider;
use super::comfyui::ComfyUiImageProvider;
use super::native::{NativeImageProtocol, NativeImageProvider};
use super::openai::OpenAiCompatibleImageProvider;
use super::openai_edit::OpenAiCompatibleImageEditProvider;
use super::sd_webui::StableDiffusionWebUiImageProvider;
use super::support::internal_error;
use a4n_domain::ProviderError as AppError;
use a4n_domain::image::{
    CLIPROXY_IMAGE_BACKEND, COMFYUI_IMAGE_BACKEND, OPENAI_CHAT_IMAGE_BACKEND,
    OPENAI_COMPATIBLE_IMAGE_BACKEND, OPENAI_COMPATIBLE_IMAGE_EDIT_BACKEND,
    STABLE_DIFFUSION_IMAGE_BACKEND,
};
use a4n_image_contract::ImageGenerationRequest;
use a4n_image_provider_contract::{ImageGenerationResult, ImageProvider};
use async_trait::async_trait;
use serde_json::Value;

/// 选择 provider。
pub fn pick_image_provider(
    identity: &a4n_domain::provider_access::ProviderExecutionIdentity,
    base_url: &str,
    api_key: &str,
) -> Result<Box<dyn ImageProvider>, AppError> {
    identity
        .validate_for(a4n_domain::provider_access::ModelModality::Image)
        .map_err(AppError::Configuration)?;
    identity
        .validate_api_key(Some(api_key))
        .map_err(AppError::Configuration)?;
    let backend = identity.adapter.backend_id();
    let client = a4n_provider_http::ProviderHttpClient::new(identity, base_url, 300, 20, true)?;
    let inner: Result<Box<dyn ImageProvider>, AppError> = match backend {
        "seedream-image" => Ok(Box::new(NativeImageProvider::new(
            NativeImageProtocol::Seedream,
            base_url,
            api_key,
            client,
        )?)),
        "dashscope-image" => Ok(Box::new(NativeImageProvider::new(
            NativeImageProtocol::Dashscope,
            base_url,
            api_key,
            client,
        )?)),
        OPENAI_COMPATIBLE_IMAGE_BACKEND => Ok(Box::new(OpenAiCompatibleImageProvider::new(
            base_url, api_key, client,
        )?)),
        OPENAI_COMPATIBLE_IMAGE_EDIT_BACKEND => Ok(Box::new(
            OpenAiCompatibleImageEditProvider::new(base_url, api_key, client)?,
        )),
        OPENAI_CHAT_IMAGE_BACKEND => Ok(Box::new(ChatCompletionsImageProvider::new(
            base_url, api_key, client,
        )?)),
        CLIPROXY_IMAGE_BACKEND => Ok(Box::new(CliProxyImageProvider::new(
            base_url, api_key, client,
        )?)),
        STABLE_DIFFUSION_IMAGE_BACKEND => Ok(Box::new(StableDiffusionWebUiImageProvider::new(
            base_url, client,
        )?)),
        COMFYUI_IMAGE_BACKEND => Ok(Box::new(ComfyUiImageProvider::new(base_url, client)?)),
        _ => Err(internal_error(format!("未知 backend={backend}"))),
    };
    Ok(Box::new(ValidatedImageProvider {
        identity: identity.clone(),
        inner: inner?,
    }))
}

struct ValidatedImageProvider {
    identity: a4n_domain::provider_access::ProviderExecutionIdentity,
    inner: Box<dyn ImageProvider>,
}

#[async_trait]
impl ImageProvider for ValidatedImageProvider {
    async fn generate(
        &self,
        request: ImageGenerationRequest,
    ) -> Result<ImageGenerationResult, AppError> {
        self.identity
            .validate_images(request.reference_images.len())
            .map_err(AppError::InvalidArgument)?;
        validate_request(self.identity.adapter.backend_id(), &request)?;
        self.inner.generate(request).await
    }
}

fn validate_request(backend: &str, request: &ImageGenerationRequest) -> Result<(), AppError> {
    use a4n_domain::json_contract::{OutputSchemaValidator, typed_output_schema};
    static VALIDATOR: std::sync::LazyLock<OutputSchemaValidator> = std::sync::LazyLock::new(|| {
        OutputSchemaValidator::new(&typed_output_schema::<ImageGenerationRequest>())
            .expect("static image request schema")
    });
    VALIDATOR
        .validate(
            &serde_json::to_value(request).map_err(|error| internal_error(error.to_string()))?,
        )
        .map_err(AppError::InvalidArgument)?;
    let capability = a4n_domain::image::image_provider_capabilities(backend)
        .ok_or_else(|| AppError::InvalidArgument(format!("未知图片后端：{backend}")))?;
    if !request.reference_images.is_empty() && !capability.supports_reference_images {
        return Err(AppError::InvalidArgument(format!(
            "{backend} 不支持参考图输入"
        )));
    }
    Ok(())
}

pub fn image_provider_request_body_preview(
    backend: &str,
    request: &ImageGenerationRequest,
) -> Result<Value, AppError> {
    validate_request(backend, request)?;
    match backend {
        "seedream-image" => NativeImageProtocol::Seedream.request_body(request),
        "dashscope-image" => NativeImageProtocol::Dashscope.request_body(request),
        OPENAI_COMPATIBLE_IMAGE_BACKEND => {
            OpenAiCompatibleImageProvider::request_body_preview(request)
        }
        OPENAI_COMPATIBLE_IMAGE_EDIT_BACKEND => {
            OpenAiCompatibleImageEditProvider::request_body_preview(request)
        }
        OPENAI_CHAT_IMAGE_BACKEND => ChatCompletionsImageProvider::request_body_preview(request),
        CLIPROXY_IMAGE_BACKEND => CliProxyImageProvider::request_body_preview(request),
        STABLE_DIFFUSION_IMAGE_BACKEND => StableDiffusionWebUiImageProvider::txt2img_body(request),
        COMFYUI_IMAGE_BACKEND => ComfyUiImageProvider::request_body_preview(request),
        other => Err(AppError::InvalidArgument(format!(
            "未知图片生成后端: {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use a4n_domain::image::IMAGE_PROVIDER_CAPABILITIES;

    #[test]
    fn accepts_and_previews_canonical_image_backends() {
        let request = ImageGenerationRequest {
            prompt: "draw".into(),
            width: 1024,
            height: 1024,
            model: "image-model".into(),
            reference_images: Vec::new(),
        };
        for capabilities in IMAGE_PROVIDER_CAPABILITIES {
            let backend = capabilities.backend;
            assert!(
                pick_image_provider(
                    &a4n_test_support::provider_http::provider_identity(
                        backend,
                        "http://localhost:3000"
                    ),
                    "http://localhost:3000",
                    "test-key"
                )
                .is_ok(),
                "backend should be accepted: {backend}"
            );
            assert!(
                image_provider_request_body_preview(backend, &request).is_ok(),
                "backend request preview should be available: {backend}"
            );
        }
    }

    #[test]
    fn rejects_non_image_adapter() {
        assert!(
            pick_image_provider(
                &a4n_test_support::provider_http::provider_identity(
                    "openai",
                    "http://localhost:3000"
                ),
                "http://localhost:3000",
                "test-key",
            )
            .is_err()
        );
    }

    #[test]
    fn rejects_empty_provider_base_url() {
        for capabilities in IMAGE_PROVIDER_CAPABILITIES {
            let backend = capabilities.backend;
            assert!(
                pick_image_provider(
                    &a4n_test_support::provider_http::provider_identity(backend, ""),
                    "",
                    "test-key"
                )
                .is_err(),
                "backend should require explicit base_url: {backend}"
            );
        }
    }

    #[test]
    fn openai_compatible_requires_api_key() {
        for capabilities in IMAGE_PROVIDER_CAPABILITIES
            .iter()
            .filter(|capabilities| capabilities.requires_api_key)
        {
            let backend = capabilities.backend;
            assert!(
                pick_image_provider(
                    &a4n_test_support::provider_http::provider_identity(
                        backend,
                        "http://localhost:3000"
                    ),
                    "http://localhost:3000",
                    ""
                )
                .is_err(),
                "backend should require api_key: {backend}"
            );
        }
        for capabilities in IMAGE_PROVIDER_CAPABILITIES
            .iter()
            .filter(|capabilities| !capabilities.requires_api_key)
        {
            assert!(
                pick_image_provider(
                    &a4n_test_support::provider_http::provider_identity(
                        capabilities.backend,
                        "http://localhost:3000"
                    ),
                    "http://localhost:3000",
                    ""
                )
                .is_ok()
            );
        }
    }
}
