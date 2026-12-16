use a4n_llm_provider_contract::{
    ChatRequest, LlmProtocolKind, ModelCapabilities, request_body_preview,
};
use serde_json::Value;

use super::HttpLlmProvider;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_requests_and_previews_use_the_configured_output_budget() {
        for (protocol, provider_kind) in [
            (LlmProtocolKind::OpenAiResponses, "openai-responses"),
            (LlmProtocolKind::GeminiGenerateContent, "gemini"),
        ] {
            for requested in [None, Some(8)] {
                let capabilities = ModelCapabilities {
                    max_context_tokens: 128,
                    max_output_tokens: 32,
                };
                let identity = a4n_test_support::provider_http::provider_identity(
                    provider_kind,
                    "https://example.test",
                );
                let request = ChatRequest::system_user("system", "ping", None, requested);
                let provider = HttpLlmProvider::new_with_timeout_options_and_capabilities(
                    "https://example.test",
                    "test",
                    None,
                    20,
                    None,
                    capabilities.clone(),
                    a4n_test_support::provider_http::http_client(
                        provider_kind,
                        "https://example.test",
                    )
                    .into_inner(),
                )
                .unwrap()
                .with_protocol(protocol);
                let actual = provider.build_request(&request).unwrap().build().unwrap();
                let actual: Value =
                    serde_json::from_slice(actual.body().unwrap().as_bytes().unwrap()).unwrap();
                let preview =
                    request_body_preview(&identity, "test", None, capabilities, &request).unwrap();
                assert_eq!(actual, preview);
                let budget = match protocol {
                    LlmProtocolKind::OpenAiResponses => &actual["max_output_tokens"],
                    _ => &actual["generationConfig"]["maxOutputTokens"],
                };
                assert_eq!(budget, &serde_json::json!(requested.unwrap_or(32)));
            }
        }
    }

    #[test]
    fn native_requests_use_protocol_paths_auth_and_streaming_headers() {
        for (protocol, base, path, header) in [
            (
                LlmProtocolKind::OpenAiResponses,
                "https://proxy.example/v1",
                "/v1/responses",
                "authorization",
            ),
            (
                LlmProtocolKind::GeminiGenerateContent,
                "https://proxy.example/v1beta",
                "/v1beta/models/test:streamGenerateContent",
                "x-goog-api-key",
            ),
        ] {
            let provider = HttpLlmProvider::new_with_timeout_options_and_capabilities(
                base,
                "test",
                Some("fixture".into()),
                20,
                None,
                ModelCapabilities {
                    max_context_tokens: 128,
                    max_output_tokens: 32,
                },
                a4n_test_support::provider_http::http_client("custom-chat-completions", base)
                    .into_inner(),
            )
            .unwrap()
            .with_protocol(protocol);
            let request = provider
                .build_request(&ChatRequest::system_user("system", "ping", None, Some(8)))
                .unwrap()
                .build()
                .unwrap();
            assert_eq!(request.url().path(), path);
            assert!(request.headers().contains_key(header));
            assert_eq!(request.headers()["accept"], "text/event-stream");
            if protocol == LlmProtocolKind::GeminiGenerateContent {
                assert!(!request.headers().contains_key("authorization"));
                assert_eq!(request.url().query(), Some("alt=sse"));
            }
        }
    }
}
