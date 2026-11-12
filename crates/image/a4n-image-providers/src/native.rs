use a4n_domain::ProviderError as AppError;
use a4n_image_contract::ImageGenerationRequest;
use a4n_image_provider_contract::{ImageGenerationResult, ImageProvider};
use async_trait::async_trait;
use serde_json::{Value, json};

use super::support::{
    decode_data_uri_image, download_image_url, image_provider_http_error,
    image_result_from_openai_payload, internal_error, prompt_with_reference_labels,
    required_non_empty, response_text, send_image_request,
};

#[derive(Clone, Copy)]
pub(crate) enum NativeImageProtocol {
    Seedream,
    Dashscope,
}

pub(crate) struct NativeImageProvider {
    protocol: NativeImageProtocol,
    base_url: String,
    api_key: String,
    client: a4n_provider_http::ProviderHttpClient,
}

impl NativeImageProvider {
    pub(crate) fn new(
        protocol: NativeImageProtocol,
        base_url: &str,
        api_key: &str,
        client: a4n_provider_http::ProviderHttpClient,
    ) -> Result<Self, AppError> {
        Ok(Self {
            protocol,
            base_url: required_non_empty(base_url, "base_url")?
                .trim_end_matches('/')
                .into(),
            api_key: required_non_empty(api_key.trim(), "api_key")?.into(),
            client,
        })
    }
}

impl NativeImageProtocol {
    pub(crate) fn endpoint(self) -> &'static str {
        match self {
            Self::Seedream => "/images/generations",
            Self::Dashscope => "/services/aigc/multimodal-generation/generation",
        }
    }

    pub(crate) fn request_body(self, request: &ImageGenerationRequest) -> Result<Value, AppError> {
        for image in &request.reference_images {
            decode_data_uri_image(&image.data_uri)?;
        }
        let prompt = if request.reference_images.is_empty() {
            request.prompt.clone()
        } else {
            prompt_with_reference_labels(&request.prompt, &request.reference_images)
        };
        Ok(match self {
            Self::Seedream => {
                let mut body = json!({"model":request.model, "prompt":prompt,
                    "size":format!("{}x{}", request.width, request.height),
                    "response_format":"url", "stream":false, "watermark":false,
                    "sequential_image_generation":"disabled"});
                if !request.reference_images.is_empty() {
                    body["image"] = json!(
                        request
                            .reference_images
                            .iter()
                            .map(|image| &image.data_uri)
                            .collect::<Vec<_>>()
                    );
                }
                body
            }
            Self::Dashscope => {
                let mut content: Vec<Value> = request
                    .reference_images
                    .iter()
                    .map(|image| json!({"image":image.data_uri}))
                    .collect();
                content.push(json!({"text":prompt}));
                json!({"model":request.model, "input":{"messages":[{"role":"user", "content":content}]},
                    "parameters":{"n":1, "size":format!("{}*{}",request.width,request.height), "watermark":false}})
            }
        })
    }
}

#[async_trait]
impl ImageProvider for NativeImageProvider {
    async fn generate(
        &self,
        request: ImageGenerationRequest,
    ) -> Result<ImageGenerationResult, AppError> {
        let body = self.protocol.request_body(&request)?;
        let url = format!("{}{}", self.base_url, self.protocol.endpoint());
        let response = send_image_request(
            "原生图片生成",
            self.client
                .post(&url)?
                .bearer_auth(&self.api_key)
                .json(&body),
        )
        .await?;
        let status = response.status();
        let text = response_text(response, "原生图片生成").await?;
        if !status.is_success() {
            return Err(image_provider_http_error("原生图片生成", status, &text));
        }
        match self.protocol {
            NativeImageProtocol::Seedream => {
                image_result_from_openai_payload(&self.client, &text, request.model, "Seedream")
                    .await
            }
            NativeImageProtocol::Dashscope => {
                let value: Value = serde_json::from_str(&text)
                    .map_err(|error| internal_error(format!("Qwen Image 响应无效：{error}")))?;
                if let Some(code) = value.get("code").and_then(Value::as_str) {
                    return Err(internal_error(format!(
                        "Qwen Image 返回 {code}：{}",
                        value
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("无错误详情")
                    )));
                }
                let url = value
                    .pointer("/output/choices/0/message/content")
                    .and_then(Value::as_array)
                    .and_then(|items| {
                        items
                            .iter()
                            .find_map(|item| item.get("image").and_then(Value::as_str))
                    })
                    .filter(|url| !url.trim().is_empty())
                    .ok_or_else(|| internal_error("Qwen Image 响应缺少图像地址"))?;
                let (bytes, format) = download_image_url(&self.client, url, None).await?;
                Ok(ImageGenerationResult {
                    bytes,
                    format,
                    model: request.model,
                })
            }
        }
    }
}
