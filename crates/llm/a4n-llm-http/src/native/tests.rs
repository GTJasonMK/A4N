use std::time::Instant;

use a4n_llm_provider_contract::{
    ChatImage, ChatMessage, ChatRequest, ChatResponse, LlmProtocolKind, MessageRole,
    collect_chat_chunks, encode_stream_request_body, request_body_preview,
};
use futures::{executor::block_on, stream};
use serde_json::{Map, Value, json};

use super::chunk_stream;

fn request_body(
    protocol: LlmProtocolKind,
    request: &ChatRequest,
    model: &str,
    options: Option<&Map<String, Value>>,
) -> Result<Value, a4n_error::AppError> {
    encode_stream_request_body(protocol, model, options, 100, false, request)
}

#[test]
fn structured_output_schemas_survive_each_protocol() {
    let schema = json!({"type":"object","properties":{"id":{"type":"integer","minimum":1}},"required":["id"],"additionalProperties":false});
    let request = ChatRequest::system_user("Return JSON", "choose id 1", None, Some(100))
        .with_json_schema_response_format("integer_contract", schema.clone(), true)
        .unwrap();
    assert!(request.output_schema_tokens(|text| text.len()) > 0);
    for provider in ["openai", "openai-responses", "gemini", "anthropic"] {
        let body = request_body_preview(
            &a4n_test_support::provider_http::provider_identity(provider, "https://example.test"),
            "model",
            None,
            a4n_llm_provider_contract::ModelCapabilities {
                max_context_tokens: 4096,
                max_output_tokens: 100,
            },
            &request,
        )
        .unwrap();
        let actual = match provider {
            "openai" => &body["response_format"]["json_schema"]["schema"],
            "openai-responses" => &body["text"]["format"]["schema"],
            "gemini" => &body["generationConfig"]["responseJsonSchema"],
            _ => &body["output_config"]["format"]["schema"],
        };
        assert_eq!(actual, &schema, "{provider} must not drop the schema");
    }
}

fn collect(
    protocol: LlmProtocolKind,
    events: &[Value],
) -> Result<ChatResponse, a4n_error::AppError> {
    let wire = events
        .iter()
        .map(|event| format!("event: message\r\ndata: {event}\r\n\r\n"))
        .collect::<String>();
    // Split inside UTF-8 characters and SSE delimiters, as a network stream can.
    let bytes: Vec<Result<Vec<u8>, reqwest::Error>> = wire
        .as_bytes()
        .chunks(7)
        .map(|bytes| Ok(bytes.to_vec()))
        .collect();
    let response = block_on(collect_chat_chunks(chunk_stream(
        stream::iter(bytes),
        protocol,
        1,
        "test".into(),
        Instant::now(),
    )))?;
    // Exercise the same serialization boundary used by sidecars and durable
    // Agent messages before replaying provider-specific tool context.
    Ok(serde_json::from_slice(&serde_json::to_vec(&response)?)?)
}

#[test]
fn responses_preserves_text_usage_and_reasoning_for_tool_replay() {
    let reasoning =
        json!({"type": "reasoning", "id": "rs_1", "encrypted_content": "opaque", "summary": []});
    let result = collect(LlmProtocolKind::OpenAiResponses, &[
        json!({"type": "response.output_text.delta", "delta": "查询上海"}),
        json!({"type": "response.reasoning_summary_text.delta", "delta": "先查天气"}),
        json!({"type": "response.completed", "response": {
            "status": "completed", "output": [reasoning, {
                "type": "function_call", "call_id": "call_1", "name": "weather", "arguments": "{\"city\":\"上海\"}"
            }], "usage": {"input_tokens": 5, "output_tokens": 3, "total_tokens": 8, "input_tokens_details": {"cached_tokens": 2}}
        }}),
    ]).unwrap();
    assert_eq!(result.message.content, "查询上海");
    assert_eq!(result.reasoning_content.as_deref(), Some("先查天气"));
    assert_eq!(result.finish_reason.as_deref(), Some("tool_calls"));
    assert_eq!(result.usage.unwrap().prompt_cache_hit_tokens, Some(2));
    let mut observation = ChatMessage::new(MessageRole::Tool, "晴天");
    observation.tool_call_id = Some("call_1".into());
    let mut request = ChatRequest::new(vec![result.message, observation], None, Some(100));
    request.tools = Some(vec![
        json!({"type": "function", "function": {"name": "weather", "parameters": {"type": "object"}}}),
    ]);
    let body = request_body(LlmProtocolKind::OpenAiResponses, &request, "model", None).unwrap();
    assert_eq!(body["input"][0], reasoning);
    assert_eq!(body["input"][2]["call_id"], "call_1");
    assert_eq!(body["input"][3]["type"], "function_call_output");
    assert_eq!(body["max_output_tokens"], 100);
    assert_eq!(body["store"], false);
    assert_eq!(body["tools"][0]["strict"], false);
    assert!(body["tools"][0].get("function").is_none());
}

#[test]
fn responses_keeps_final_answer_separate_from_commentary() {
    let commentary = json!({"id":"progress","type":"message","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"先核对本章来源标记。"}]});
    let answer = json!({"id":"answer","type":"message","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"{\"source_anchor_ids\":[1]}"}]});
    let response = collect(LlmProtocolKind::OpenAiResponses, &[
        json!({"type":"response.output_item.added","output_index":0,"item":commentary}),
        json!({"type":"response.output_text.delta","output_index":0,"item_id":"progress","delta":"先核对本章来源标记。"}),
        json!({"type":"response.output_item.added","output_index":1,"item":answer}),
        json!({"type":"response.output_text.delta","output_index":1,"item_id":"answer","delta":"{\"source_anchor_ids\":[1]}"}),
        json!({"type":"response.completed","response":{"status":"completed","output":[commentary,answer],"usage":{"input_tokens":5,"output_tokens":9,"total_tokens":14}}}),
    ]).unwrap();
    assert_eq!(response.message.content, "{\"source_anchor_ids\":[1]}");
    assert_eq!(response.usage.unwrap().completion_tokens, 9);
}

#[test]
fn responses_preserves_final_text_when_it_arrives_only_in_completed_output() {
    let response = collect(LlmProtocolKind::OpenAiResponses, &[
        json!({"type":"response.completed","response":{"status":"completed","output":[{"type":"message","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"{\"source_anchor_ids\":[1]}"}]}]}}),
    ]).unwrap();
    assert_eq!(response.message.content, "{\"source_anchor_ids\":[1]}");
}

#[test]
fn responses_rejects_a_final_snapshot_that_changes_emitted_text() {
    let result = collect(
        LlmProtocolKind::OpenAiResponses,
        &[
            json!({"type":"response.output_text.delta","delta":"old"}),
            json!({"type":"response.completed","response":{"status":"completed","output":[{"type":"message","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"new"}]}]}}),
        ],
    );
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("终态文本与已输出增量不一致")
    );
}

#[test]
fn gemini_preserves_signature_parallel_calls_and_usage_after_finish() {
    let result = collect(LlmProtocolKind::GeminiGenerateContent, &[
        json!({"candidates": [{"content": {"parts": [{"text": "先查天气", "thought": true}]}}]}),
        json!({"candidates": [{"content": {"parts": [
            {"functionCall": {"name": "weather", "args": {"city": "上海"}}, "thoughtSignature": "opaque-signature"},
            {"functionCall": {"name": "weather", "args": {"city": "北京"}}}
        ]}, "finishReason": "STOP"}]}),
        json!({"usageMetadata": {"promptTokenCount": 5, "candidatesTokenCount": 2, "thoughtsTokenCount": 1, "totalTokenCount": 8}}),
    ]).unwrap();
    let calls = result.message.tool_calls.as_ref().unwrap();
    assert_eq!(calls.len(), 2);
    assert_ne!(calls[0].id, calls[1].id);
    assert_eq!(result.finish_reason.as_deref(), Some("tool_calls"));
    assert_eq!(result.usage.unwrap().completion_tokens, 3);
    let mut observation = ChatMessage::new(MessageRole::Tool, "晴天");
    observation.tool_call_id = Some(calls[0].id.clone());
    let request = ChatRequest::new(vec![result.message, observation], None, Some(100));
    let body = request_body(
        LlmProtocolKind::GeminiGenerateContent,
        &request,
        "model",
        None,
    )
    .unwrap();
    assert_eq!(
        body["contents"][0]["parts"][0]["thoughtSignature"],
        "opaque-signature"
    );
    assert_eq!(
        body["contents"][1]["parts"][0]["functionResponse"]["name"],
        "weather"
    );
    assert_eq!(body["generationConfig"]["maxOutputTokens"], 100);
    let second = collect(LlmProtocolKind::GeminiGenerateContent, &[
        json!({"candidates": [{"content": {"parts": [{"functionCall": {"name": "weather", "args": {}}}]}, "finishReason": "STOP"}]}),
    ]).unwrap();
    assert_ne!(
        second.message.tool_calls.unwrap()[0].id,
        request.messages[0].tool_calls.as_ref().unwrap()[0].id
    );
}

#[test]
fn native_protocols_reject_missing_terminal_and_surface_truncation_or_errors() {
    assert!(
        collect(
            LlmProtocolKind::OpenAiResponses,
            &[json!({"type": "response.output_text.delta", "delta": "partial"})]
        )
        .is_err()
    );
    assert!(
        collect(
            LlmProtocolKind::GeminiGenerateContent,
            &[json!({"candidates": [{"content": {"parts": [{"text": "partial"}]}}]})]
        )
        .is_err()
    );
    assert!(
        collect(
            LlmProtocolKind::GeminiGenerateContent,
            &[json!({"promptFeedback": {"blockReason": "SAFETY"}})]
        )
        .is_err()
    );
    assert!(
        collect(
            LlmProtocolKind::OpenAiResponses,
            &[json!({"type": "response.failed", "response": {"error": {"message": "rate limit"}}})]
        )
        .is_err()
    );
    assert!(
        collect(LlmProtocolKind::OpenAiResponses, &[json!({"type": "response.incomplete", "response": {
            "status": "incomplete", "incomplete_details": {"reason": "max_output_tokens"}, "output": []
        }})])
        .is_err()
    );
}

#[test]
fn native_json_requests_map_owned_fields_and_reject_unsupported_options() {
    let mut request = ChatRequest::system_user("JSON only", "hello", Some(0.2), Some(100))
        .with_json_response_format();
    let responses =
        request_body(LlmProtocolKind::OpenAiResponses, &request, "model", None).unwrap();
    assert_eq!(responses["text"]["format"]["type"], "json_object");
    let gemini = request_body(
        LlmProtocolKind::GeminiGenerateContent,
        &request,
        "model",
        None,
    )
    .unwrap();
    assert_eq!(gemini["systemInstruction"]["parts"][0]["text"], "JSON only");
    assert_eq!(
        gemini["generationConfig"]["responseMimeType"],
        "application/json"
    );
    assert!(
        request_body(
            LlmProtocolKind::GeminiGenerateContent,
            &request,
            "model",
            json!({"generationConfig": {"maxOutputTokens": 1}}).as_object(),
        )
        .is_err()
    );
    request.stop_sequences = Some(vec!["STOP".into()]);
    assert!(request_body(LlmProtocolKind::OpenAiResponses, &request, "model", None).is_err());
}

#[test]
fn native_vision_requests_encode_images_for_responses_and_gemini() {
    let mut request = ChatRequest::system_user("system", "检查这张图", None, Some(100));
    request.vision_images = vec![ChatImage {
        media_type: "image/jpeg".into(),
        data_base64: "aGVsbG8".into(),
    }];
    let responses =
        request_body(LlmProtocolKind::OpenAiResponses, &request, "model", None).unwrap();
    assert_eq!(responses["input"][1]["content"][1]["type"], "input_image");
    assert_eq!(
        responses["input"][1]["content"][1]["image_url"],
        "data:image/jpeg;base64,aGVsbG8"
    );
    let gemini = request_body(
        LlmProtocolKind::GeminiGenerateContent,
        &request,
        "model",
        None,
    )
    .unwrap();
    assert_eq!(
        gemini["contents"][0]["parts"][1]["inlineData"]["mimeType"],
        "image/jpeg"
    );
    assert_eq!(
        gemini["contents"][0]["parts"][1]["inlineData"]["data"],
        "aGVsbG8"
    );
}

#[test]
fn responses_preserves_all_stable_boundaries_and_skips_dynamic_cache_writes() {
    let mut request =
        ChatRequest::system_user("stable rules", "shared context\nnew task", None, None);
    request
        .add_cache_breakpoint(1, "shared context".len())
        .unwrap();
    let options = json!({"prompt_cache_options": {"mode": "explicit"}});
    request
        .configure_prompt_cache("openai-responses", "proxy-alias", Some(&options), Some(7))
        .unwrap();
    let body = request_body(
        LlmProtocolKind::OpenAiResponses,
        &request,
        "proxy-alias",
        None,
    )
    .unwrap();
    assert_eq!(body["prompt_cache_options"]["mode"], "explicit");
    for (index, text) in [(0, "stable rules"), (1, "shared context")] {
        assert_eq!(body["input"][index]["content"][0]["text"], text);
        assert_eq!(
            body["input"][index]["content"][0]["prompt_cache_breakpoint"]["mode"],
            "explicit"
        );
    }
    assert_eq!(body["input"][1]["content"][1]["text"], "\nnew task");
    assert!(
        body["input"][1]["content"][1]
            .get("prompt_cache_breakpoint")
            .is_none()
    );
}

#[test]
fn responses_caches_native_dialogue_from_its_first_user_message() {
    let mut request = ChatRequest::system_user("agent rules", "initial task", None, None);
    let options = json!({"prompt_cache_options": {}});
    request
        .configure_prompt_cache("openai-responses", "proxy-alias", Some(&options), Some(7))
        .unwrap();
    let body = request_body(
        LlmProtocolKind::OpenAiResponses,
        &request,
        "proxy-alias",
        None,
    )
    .unwrap();
    assert_eq!(body["prompt_cache_options"]["mode"], "implicit");
    assert_eq!(body["input"][1]["content"], "initial task");
}

#[test]
fn native_usage_normalizes_cache_misses_and_preserves_write_tokens() {
    let response = collect(
        LlmProtocolKind::OpenAiResponses,
        &[
            json!({"type":"response.output_text.delta","delta":"ok"}),
            json!({"type": "response.completed", "response": {
                "status": "completed", "output": [],
                "usage": {"input_tokens": 10000, "output_tokens": 100, "total_tokens": 10100,
                    "input_tokens_details": {"cached_tokens": 9000, "cache_write_tokens": 400}}
            }}),
        ],
    )
    .unwrap();
    let usage = response.usage.unwrap();
    assert_eq!(usage.prompt_cache_hit_tokens, Some(9000));
    assert_eq!(usage.prompt_cache_miss_tokens, Some(1000));
    assert_eq!(usage.prompt_cache_write_tokens, Some(400));
    let response = collect(LlmProtocolKind::GeminiGenerateContent, &[
        json!({"candidates": [{"content": {"parts": [{"text": "ok"}]}, "finishReason": "STOP"}]}),
        json!({"usageMetadata": {"promptTokenCount": 10000, "totalTokenCount": 10100,
            "cachedContentTokenCount": 9000}})
    ]).unwrap();
    assert_eq!(response.usage.unwrap().prompt_cache_miss_tokens, Some(1000));
    let error = collect(LlmProtocolKind::GeminiGenerateContent, &[
        json!({"candidates": [{"content": {"parts": [{"text": "ok"}]}, "finishReason": "STOP"}],
            "usageMetadata": {"promptTokenCount": 100, "totalTokenCount": 101, "cachedContentTokenCount": 101}})
    ]).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("缓存命中 token 数超过 prompt token 数")
    );
}
