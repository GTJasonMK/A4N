use a4n_error::AppError;
use a4n_llm_provider_contract::{ChatChunk, LlmProvider, ModelCapabilities};
use a4n_llm_provider_contract::{ChatMessage, ChatRequest, ResponseFormat};
use async_trait::async_trait;
use futures::Stream;
use std::pin::Pin;

pub(super) struct OutputFormatProvider {
    pub(super) identity: a4n_domain::provider_access::ProviderExecutionIdentity,
    pub(super) inner: Box<dyn LlmProvider>,
}

#[async_trait]
impl LlmProvider for OutputFormatProvider {
    async fn chat_stream(
        &self,
        request: ChatRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = Result<ChatChunk, AppError>> + Send>>, AppError> {
        self.identity
            .validate_text(
                request
                    .tools
                    .as_ref()
                    .is_some_and(|tools| !tools.is_empty()),
                !request.vision_images.is_empty(),
            )
            .map_err(AppError::ConfigError)?;
        self.inner
            .chat_stream(prepare_output_format(&self.identity, request)?)
            .await
    }
    fn model_name(&self) -> &str {
        self.inner.model_name()
    }
    fn capabilities(&self) -> ModelCapabilities {
        self.inner.capabilities()
    }
    fn count_tokens(&self, text: &str) -> usize {
        self.inner.count_tokens(text)
    }
    fn count_messages_tokens(&self, messages: &[ChatMessage]) -> usize {
        self.inner.count_messages_tokens(messages)
    }
}

/// Compatibility is a declared protocol choice, never an HTTP-error fallback.
/// Explicit strict schemas are rejected if the preset cannot enforce them.
pub fn prepare_output_format(
    identity: &a4n_domain::provider_access::ProviderExecutionIdentity,
    mut request: ChatRequest,
) -> Result<ChatRequest, AppError> {
    request.protect_output_contract()?;
    let Some(format) = request.response_format.as_ref() else {
        return Ok(request);
    };
    format.validate().map_err(AppError::InvalidArgument)?;
    if format.json_schema.is_none() {
        return Ok(request);
    }
    if identity.text_options.native_json_schema {
        return Ok(request);
    }
    let schema = format
        .json_schema
        .as_ref()
        .expect("validated schema format");
    if schema.strict {
        return Err(AppError::ConfigError(format!(
            "{} 接入服务未声明原生严格 Schema 能力，不能执行 strict=true 请求",
            identity.service_id
        )));
    }
    request.response_format = Some(ResponseFormat::json_object());
    if let Some(trace) = request.trace_context.as_mut() {
        trace.context_plan_json = None;
        trace.context_pack_refs_json = None;
    }
    Ok(request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn schema_mode_is_explicit_and_never_silently_weakens_strict_requests() {
        let request = ChatRequest::system_user("system", "task", None, None)
            .with_json_schema_response_format(
                "test",
                json!({"type":"object","properties":{"id":{"type":"integer"}}}),
                false,
            )
            .unwrap();
        assert_eq!(
            prepare_output_format(
                &a4n_test_support::provider_http::provider_identity(
                    "openai-responses",
                    "https://example.test"
                ),
                request.clone()
            )
            .unwrap()
            .response_format
            .unwrap()
            .r#type,
            "json_schema"
        );
        let prompt_only = prepare_output_format(
            &a4n_test_support::provider_http::provider_identity("deepseek", "https://example.test"),
            request.clone(),
        )
        .unwrap();
        assert_eq!(prompt_only.response_format.unwrap().r#type, "json_object");
        assert!(
            prompt_only
                .messages
                .iter()
                .any(|message| message.content.contains("[A4N_OUTPUT_CONTRACT]"))
        );
        let mut strict = request;
        strict
            .response_format
            .as_mut()
            .unwrap()
            .json_schema
            .as_mut()
            .unwrap()
            .strict = true;
        assert!(
            prepare_output_format(
                &a4n_test_support::provider_http::provider_identity(
                    "deepseek",
                    "https://example.test"
                ),
                strict
            )
            .is_err()
        );
    }
}
