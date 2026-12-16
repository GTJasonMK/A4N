use a4n_error::AppError;
use a4n_llm_provider_contract::{ChatRequest, LlmProtocolKind, encode_stream_request_body};
use reqwest::{RequestBuilder, Url};

use super::HttpLlmProvider;

impl HttpLlmProvider {
    pub(crate) fn build_request(&self, request: &ChatRequest) -> Result<RequestBuilder, AppError> {
        let mut builder = match self.protocol {
            LlmProtocolKind::OpenAiChatCompletions => self
                .client
                .post(format!("{}/chat/completions", self.base_url)),
            LlmProtocolKind::OpenAiResponses => self
                .client
                .post(format!("{}/responses", self.base_url))
                .header("accept", "text/event-stream"),
            LlmProtocolKind::GeminiGenerateContent => {
                let mut url = Url::parse(&self.base_url)
                    .map_err(|error| AppError::ConfigError(format!("Gemini 地址无效: {error}")))?;
                let model = self.model.strip_prefix("models/").unwrap_or(&self.model);
                url.path_segments_mut()
                    .map_err(|_| AppError::ConfigError("Gemini 地址必须支持路径".into()))?
                    .pop_if_empty()
                    .push("models")
                    .push(&format!("{model}:streamGenerateContent"));
                url.query_pairs_mut().append_pair("alt", "sse");
                self.client.post(url).header("accept", "text/event-stream")
            }
            LlmProtocolKind::AnthropicMessages => {
                return Err(AppError::ConfigError(
                    "Anthropic 请求需使用 Messages 适配器".into(),
                ));
            }
        };
        if let Some(key) = &self.api_key {
            builder = if self.protocol == LlmProtocolKind::GeminiGenerateContent {
                builder.header("x-goog-api-key", key)
            } else {
                builder.bearer_auth(key)
            };
        }
        let body = encode_stream_request_body(
            self.protocol,
            &self.model,
            self.extra_body.as_ref(),
            self.caps.max_output_tokens,
            self.replay_reasoning,
            request,
        )?;
        Ok(builder.json(&body))
    }
}
