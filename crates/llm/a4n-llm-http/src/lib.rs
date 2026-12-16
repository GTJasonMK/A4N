//! HTTP transport and stream decoding for LLM providers.

mod anthropic;
#[cfg(test)]
mod contract_matrix;
mod errors;
mod native;
mod output_format;
mod provider;
mod response;
mod sse;
mod stream;
#[cfg(test)]
mod tests;
mod transport;

use anthropic::AnthropicLlmProvider;
use provider::HttpLlmProvider;

use a4n_domain::provider_access::ProviderExecutionIdentity;
use a4n_error::AppError;
use a4n_llm_provider_contract::{
    LlmProtocolKind, LlmProvider, ModelCapabilities, validate_llm_execution,
    validate_prompt_cache_options,
};
use serde_json::Value;

pub fn pick_llm_provider(
    identity: &ProviderExecutionIdentity,
    base_url: String,
    model: String,
    api_key: Option<String>,
    timeout_secs: u64,
    extra_body_json: Option<Value>,
    capabilities: ModelCapabilities,
) -> Result<Box<dyn LlmProvider>, AppError> {
    validate_llm_execution(identity, extra_body_json.as_ref())?;
    identity
        .validate_api_key(api_key.as_deref())
        .map_err(AppError::ConfigError)?;
    let provider = identity.adapter.backend_id();
    let client = a4n_provider_http::ProviderHttpClient::new(
        identity,
        &base_url,
        errors::normalized_timeout_secs(timeout_secs),
        errors::normalized_connect_timeout_secs(timeout_secs),
        false,
    )?
    .into_inner();
    validate_prompt_cache_options(provider, extra_body_json.as_ref())?;
    let result: Result<Box<dyn LlmProvider>, AppError> =
        match LlmProtocolKind::for_provider(provider) {
            Some(
                protocol @ (LlmProtocolKind::OpenAiChatCompletions
                | LlmProtocolKind::OpenAiResponses
                | LlmProtocolKind::GeminiGenerateContent),
            ) => Ok(Box::new(
                HttpLlmProvider::new_with_timeout_options_and_capabilities(
                    base_url,
                    model,
                    api_key,
                    timeout_secs,
                    extra_body_json,
                    capabilities,
                    client,
                )?
                .with_protocol(protocol)
                .with_reasoning_replay(identity.text_options.reasoning_replay),
            )),
            Some(LlmProtocolKind::AnthropicMessages) => Ok(Box::new(AnthropicLlmProvider::new(
                base_url,
                model,
                api_key,
                timeout_secs,
                extra_body_json,
                capabilities,
                client,
            )?)),
            None => Err(AppError::ConfigError(format!(
                "不支持的 LLM provider: {provider}"
            ))),
        };
    Ok(Box::new(output_format::OutputFormatProvider {
        identity: identity.clone(),
        inner: result?,
    }))
}
