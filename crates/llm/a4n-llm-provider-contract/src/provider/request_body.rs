use a4n_domain::provider_access::{ModelModality, ProviderExecutionIdentity};
use a4n_error::AppError;
use serde_json::{Map, Value};

use super::{
    ChatRequest, LlmProtocolKind, ModelCapabilities, normalize_extra_body, prepare_output_format,
    validate_prompt_cache_options,
};

mod anthropic;
mod cache;
mod chat_completions;
mod gemini;
mod responses;

/// Encodes a provider's streaming JSON body for submission and request history.
pub fn encode_stream_request_body(
    protocol: LlmProtocolKind,
    model: &str,
    extra_body: Option<&Map<String, Value>>,
    max_output_tokens: usize,
    replay_reasoning: bool,
    request: &ChatRequest,
) -> Result<Value, AppError> {
    let body = extra_body.cloned().unwrap_or_default();
    match protocol {
        LlmProtocolKind::OpenAiChatCompletions => chat_completions::request_body(
            request,
            model,
            body,
            max_output_tokens,
            replay_reasoning,
        ),
        LlmProtocolKind::OpenAiResponses => {
            responses::request_body(request, model, body, max_output_tokens)
        }
        LlmProtocolKind::GeminiGenerateContent => {
            gemini::request_body(request, body, max_output_tokens)
        }
        LlmProtocolKind::AnthropicMessages => {
            anthropic::request_body(request, model, body, max_output_tokens)
        }
    }
}

pub fn request_body_preview(
    identity: &ProviderExecutionIdentity,
    model: &str,
    extra_body_json: Option<Value>,
    capabilities: ModelCapabilities,
    request: &ChatRequest,
) -> Result<Value, AppError> {
    validate_llm_execution(identity, extra_body_json.as_ref())?;
    identity
        .validate_text(
            request
                .tools
                .as_ref()
                .is_some_and(|tools| !tools.is_empty()),
            !request.vision_images.is_empty(),
        )
        .map_err(AppError::ConfigError)?;
    let provider = identity.adapter.backend_id();
    validate_prompt_cache_options(provider, extra_body_json.as_ref())?;
    let request = prepare_output_format(identity, request.clone())?;
    let protocol = LlmProtocolKind::for_provider(provider)
        .ok_or_else(|| AppError::ConfigError(format!("不支持的 LLM provider: {provider}")))?;
    let extra_body = normalize_extra_body(extra_body_json)?;
    encode_stream_request_body(
        protocol,
        model,
        extra_body.as_ref(),
        capabilities.max_output_tokens,
        identity.text_options.reasoning_replay,
        &request,
    )
}

pub fn validate_llm_execution(
    identity: &ProviderExecutionIdentity,
    options: Option<&Value>,
) -> Result<(), AppError> {
    identity
        .validate_for(ModelModality::Llm)
        .map_err(AppError::ConfigError)?;
    identity
        .validate_cache_options(
            options.is_some_and(|value| value.get("prompt_cache_options").is_some()),
        )
        .map_err(AppError::ConfigError)
}

fn required_string<'a>(value: &'a Value, field: &str) -> Result<&'a str, AppError> {
    value
        .as_str()
        .filter(|text| !text.is_empty())
        .ok_or_else(|| AppError::LlmError(format!("模型协议字段 {field} 必须是非空字符串")))
}

fn function_definition(value: &Value) -> Result<&Value, AppError> {
    if value["type"] != "function" || !value["function"].is_object() {
        return Err(AppError::InvalidArgument(
            "模型工具必须是 function 定义".into(),
        ));
    }
    required_string(&value["function"]["name"], "function.name")?;
    Ok(&value["function"])
}
