mod parser;
mod request;
#[cfg(test)]
mod tests;

use self::parser::{ChatImagePayload, extract_chat_image_payload};
use self::request::chat_request_body;
use crate::support::{
    detect_format_from_bytes, download_image_url, image_provider_http_error, required_non_empty,
    response_text, send_image_request,
};
use a4n_domain::ProviderError as AppError;
use a4n_image_contract::ImageGenerationRequest;
use a4n_image_provider_contract::{ImageGenerationResult, ImageProvider};
use async_trait::async_trait;
use serde_json::Value;

pub(crate) struct ChatCompletionsImageProvider {
    base_url: String,
    api_key: String,
    client: a4n_provider_http::ProviderHttpClient,
}

impl ChatCompletionsImageProvider {
    pub(crate) fn new(
        base_url: &str,
        api_key: &str,
        client: a4n_provider_http::ProviderHttpClient,
    ) -> Result<Self, AppError> {
        Ok(Self {
            base_url: required_non_empty(base_url, "base_url")?
                .trim_end_matches('/')
                .to_string(),
            api_key: required_non_empty(api_key, "api_key")?.to_string(),
            client,
        })
    }

    pub(crate) fn request_body_preview(req: &ImageGenerationRequest) -> Result<Value, AppError> {
        chat_request_body(req)
    }
}

#[async_trait]
impl ImageProvider for ChatCompletionsImageProvider {
    async fn generate(
        &self,
        req: ImageGenerationRequest,
    ) -> Result<ImageGenerationResult, AppError> {
        let url = format!("{}/chat/completions", self.base_url);
        let body = chat_request_body(&req)?;

        tracing::debug!(
            "chat-completions image POST {url} model={} {}x{}",
            req.model,
            req.width,
            req.height
        );

        let resp = send_image_request(
            "chat-completions 图像生成请求失败",
            self.client
                .post(&url)?
                .bearer_auth(&self.api_key)
                .header(reqwest::header::ACCEPT, "application/json")
                .json(&body),
        )
        .await?;

        let status = resp.status();
        let text = response_text(resp, "chat-completions 图像生成").await?;
        if !status.is_success() {
            return Err(image_provider_http_error(
                "chat-completions 图像生成",
                status,
                &text,
            ));
        }

        let payload = extract_chat_image_payload(&text)?;
        let (bytes, format) = match payload {
            ChatImagePayload::DataUri { format, bytes } => (bytes, format),
            ChatImagePayload::Base64 { format, bytes } => {
                let format = match format {
                    Some(f) => f,
                    None => detect_format_from_bytes(&bytes)?,
                };
                (bytes, format)
            }
            ChatImagePayload::Url(url) => {
                tracing::debug!("chat-completions 返回 URL，下载：{url}");
                download_image_url(&self.client, &url, None).await?
            }
        };

        crate::support::image_format_hint(Some(&format), &bytes)?;
        Ok(ImageGenerationResult {
            bytes,
            format,
            model: req.model,
        })
    }
}
