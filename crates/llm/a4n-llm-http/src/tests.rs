use super::errors::*;
use super::provider::HttpLlmProvider;
use super::response::*;
use super::sse::*;
use a4n_error::AppError;
use a4n_llm_provider_contract::{
    ChatChunk, ChatImage, ChatMessage, ChatRequest, ModelCapabilities, normalize_extra_body,
};
use reqwest::StatusCode;
use serde_json::{Value, json};

fn parse_data_line(line: &str) -> Result<ChatChunk, AppError> {
    match parse_sse_data_line(line.as_bytes()) {
        ParsedSseLine::Chunk(item) => item,
        ParsedSseLine::Ignored => panic!("data line should not be ignored"),
        ParsedSseLine::Done => panic!("data line should contain a chunk"),
    }
}

fn request_body_json(request: Result<reqwest::RequestBuilder, AppError>) -> Value {
    let request = request.expect("valid request");
    let request = request.build().expect("request should build");
    let body = request
        .body()
        .and_then(reqwest::Body::as_bytes)
        .expect("request should have an in-memory JSON body");
    serde_json::from_slice(body).expect("request body should be JSON")
}

#[test]
fn thinking_tool_state_is_replayed_only_for_the_matching_provider() {
    let mut message = ChatMessage::assistant("");
    message.tool_calls = Some(vec![a4n_llm_provider_contract::ToolCall {
        id: "opaque-id".into(),
        name: "get_project".into(),
        arguments: json!({}),
        stream_index: None,
        provider_metadata: Some(json!({"native_signature":"preserved"})),
    }]);
    message
        .preserve_tool_reasoning(Some("provider replay state"))
        .unwrap();
    let request = ChatRequest::new(vec![message], None, Some(100));
    let provider =
        HttpLlmProvider::new_with_timeout("https://example.test/v1", "deepseek-flash", None, 60)
            .with_reasoning_replay(true);
    let value = request_body_json(provider.build_request(&request, true));
    assert_eq!(
        value["messages"][0]["reasoning_content"],
        "provider replay state"
    );
    assert!(
        value["messages"][0]["tool_calls"][0]
            .get("provider_metadata")
            .is_none()
    );
    let other = HttpLlmProvider::new_with_timeout("https://example.test/v1", "gpt", None, 60);
    assert!(
        request_body_json(other.build_request(&request, true))["messages"][0]
            .get("reasoning_content")
            .is_none()
    );
    let snapshot = request.snapshot_value().unwrap();
    let replayed = ChatRequest::from_snapshot_value(snapshot).unwrap();
    assert_eq!(
        request_body_json(provider.build_request(&replayed, true))["messages"][0]["reasoning_content"],
        "provider replay state"
    );
    let mut direct_tool = replayed;
    direct_tool.messages[0].tool_calls.as_mut().unwrap()[0].provider_metadata = None;
    assert_eq!(
        request_body_json(provider.build_request(&direct_tool, true))["messages"][0]["reasoning_content"],
        ""
    );
}

#[test]
fn native_agent_initial_request_keeps_implicit_cache_on_the_wire() {
    let provider =
        HttpLlmProvider::new_with_timeout("https://example.test/v1", "proxy-alias", None, 30);
    let mut request = ChatRequest::system_user("agent rules", "initial task", None, None);
    let options = json!({"prompt_cache_options": {}});
    request
        .configure_prompt_cache("openai", "proxy-alias", Some(&options), Some(7))
        .unwrap();
    let body = request_body_json(provider.build_request(&request, true));
    assert_eq!(body["prompt_cache_options"]["mode"], "implicit");
    assert_eq!(body["messages"][1]["content"], "initial task");
}

#[test]
fn model_name_alone_does_not_add_openai_cache_fields() {
    let provider =
        HttpLlmProvider::new_with_timeout("https://example.test/v1", "gpt-6-luna", None, 30);
    for provider_name in ["openai", "custom-chat-completions"] {
        let mut request = ChatRequest::system_user("rules", "task", None, None);
        request
            .configure_prompt_cache(provider_name, "gpt-6-luna", None, Some(7))
            .unwrap();

        let body = request_body_json(provider.build_request(&request, true));
        assert_eq!(body["messages"][0]["content"], "rules");
        assert_eq!(body["messages"][1]["content"], "task");
        assert!(body.get("prompt_cache_key").is_none());
        assert!(body.get("prompt_cache_options").is_none());
    }
}

#[test]
fn openai_compatible_request_encodes_vision_images_as_image_url_parts() {
    let provider =
        HttpLlmProvider::new_with_timeout("https://example.test/v1", "vision-model", None, 30);
    let mut request = ChatRequest::system_user("system", "检查这张图", None, Some(100));
    request.vision_images = vec![ChatImage {
        media_type: "image/png".into(),
        data_base64: "aGVsbG8".into(),
    }];
    let body = request_body_json(provider.build_request(&request, true));
    assert_eq!(body["messages"][1]["content"][0]["type"], "text");
    assert_eq!(
        body["messages"][1]["content"][1]["image_url"]["url"],
        "data:image/png;base64,aGVsbG8"
    );
}

#[test]
fn provider_factory_rejects_foreign_cache_options_before_http_dispatch() {
    for provider in ["gemini", "anthropic", "deepseek"] {
        let error = super::pick_llm_provider(
            &a4n_test_support::provider_http::provider_identity(provider, "https://example.test"),
            "https://example.test".into(),
            "alias".into(),
            None,
            30,
            Some(json!({"prompt_cache_options": {"mode": "explicit"}})),
            ModelCapabilities {
                max_context_tokens: 4096,
                max_output_tokens: 1024,
            },
        )
        .err()
        .expect("foreign cache options must be rejected");
        assert!(error.to_string().contains("未启用 prompt_cache_options"));
    }
}

#[test]
fn completion_budget_uses_the_model_protocol_without_duplicate_limits() {
    let request = ChatRequest::system_user("system", "user", Some(0.2), Some(4096));
    for model in [
        "o1",
        "o3",
        "o3-mini",
        "o3-2025-04-16",
        "o4-mini",
        "openai/o3",
    ] {
        let provider =
            HttpLlmProvider::new_with_timeout("https://example.test/v1", model, None, 30);
        let body = request_body_json(provider.build_request(&request, true));
        assert_eq!(body["max_completion_tokens"], 4096);
        assert!(body.get("max_tokens").is_none());
        assert!(body.get("temperature").is_none());
        assert_eq!(body["n"], 1);
    }
    for model in ["gpt-4o", "deepseek-chat", "qwen", "o35-custom"] {
        let provider =
            HttpLlmProvider::new_with_timeout("https://example.test/v1", model, None, 30);
        let body = request_body_json(provider.build_request(&request, true));
        assert_eq!(body["max_tokens"], 4096);
        assert!(body.get("max_completion_tokens").is_none());
        assert!(body.get("temperature").is_some());
    }
    let gpt6 =
        HttpLlmProvider::new_with_timeout("https://example.test/v1", "gpt-6.1-sol", None, 30);
    let body = request_body_json(gpt6.build_request(&request, true));
    assert_eq!(body["max_completion_tokens"], 4096);
    assert!(body.get("max_tokens").is_none());
    assert!(body.get("temperature").is_none());
}

#[test]
fn parse_sse_data_line_accepts_valid_chunk() {
    let chunk = parse_data_line(
        r#"data: {"choices":[{"index":0,"delta":{"content":"你好"},"finish_reason":"stop"}]}"#,
    )
    .expect("valid chunk");

    assert_eq!(chunk.content.as_deref(), Some("你好"));
    assert_eq!(chunk.reasoning_content.as_deref(), None);
    assert_eq!(chunk.finish_reason.as_deref(), Some("stop"));
    assert_eq!(chunk.index, 0);
    assert!(chunk.usage.is_none());
}

#[test]
fn parse_sse_data_line_accepts_reasoning_chunk_without_content() {
    let chunk = parse_data_line(
        r#"data: {"choices":[{"index":0,"delta":{"content":null,"reasoning_content":"正在分析"},"finish_reason":null}]}"#,
    )
    .expect("reasoning chunk");

    assert_eq!(chunk.content.as_deref(), None);
    assert_eq!(chunk.reasoning_content.as_deref(), Some("正在分析"));
    assert_eq!(chunk.finish_reason.as_deref(), None);
    assert_eq!(chunk.index, 0);
    assert!(chunk.usage.is_none());
}

#[test]
fn single_response_stream_rejects_additional_choices() {
    let choice =
        |index| json!({"index": index, "delta": {"content": "answer"}, "finish_reason": "stop"});
    for choices in [vec![choice(1)], vec![choice(0), choice(1)]] {
        let line = format!("data: {}", json!({"choices": choices}));
        let error =
            parse_data_line(&line).expect_err("choices must never be silently mixed or discarded");
        assert!(error.to_string().contains("一个候选"));
    }
}

#[test]
fn parse_sse_data_line_keeps_openai_tool_call_deltas() {
    let first_line = format!(
        "data: {}",
        json!({
            "choices": [{
                "index": 0,
                "delta": {"tool_calls": [{
                    "index": 0,
                    "id": "call-1",
                    "function": {"name": "locate", "arguments": "{\"project_id\":"}
                }]},
                "finish_reason": null
            }]
        })
    );
    let first = parse_data_line(&first_line).expect("tool-call delta");
    let call = first
        .tool_calls
        .expect("tool call should be parsed")
        .remove(0);
    assert_eq!(call.id, "call-1");
    assert_eq!(call.name, "locate");
    assert_eq!(call.arguments, Value::String("{\"project_id\":".into()));
    assert_eq!(call.stream_index, Some(0));

    let continuation = parse_data_line(
        r#"data: {"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"7}"}}]},"finish_reason":"tool_calls"}]}"#,
    )
    .expect("tool-call continuation");
    let call = continuation
        .tool_calls
        .expect("continuation should be parsed")
        .remove(0);
    assert!(call.id.is_empty());
    assert_eq!(call.stream_index, Some(0));
    assert_eq!(call.arguments, Value::String("7}".into()));
}

#[test]
fn parse_sse_data_line_recognizes_done_marker() {
    assert!(matches!(
        parse_sse_data_line(b"data: [DONE]"),
        ParsedSseLine::Done
    ));
}

#[test]
fn malformed_tool_call_shapes_are_not_silently_dropped() {
    for tool_calls in [json!({}), json!("invalid"), json!([{"index":0,"id":1}])] {
        let line = format!(
            "data: {}",
            json!({
                "choices":[{"index":0,"delta":{"tool_calls":tool_calls},"finish_reason":"stop"}]
            })
        );
        assert!(matches!(
            parse_sse_data_line(line.as_bytes()),
            ParsedSseLine::Chunk(Err(_))
        ));
    }
}

#[test]
fn drain_sse_lines_stops_at_done_and_records_terminal_chunk() {
    let mut buffer = concat!(
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n",
        "data: {not valid json}\n\n"
    )
    .as_bytes()
    .to_vec();
    let mut queue = std::collections::VecDeque::new();

    let outcome = drain_sse_lines(&mut buffer, &mut queue);

    assert!(outcome.done);
    assert!(outcome.terminal_chunk_seen);
    assert_eq!(outcome.parsed_chunks, 1);
    assert!(buffer.is_empty());
    assert_eq!(queue.len(), 1);
    assert!(queue.pop_front().expect("terminal chunk").is_ok());
}

#[test]
#[ignore = "manual performance measurement; run with --release --ignored --nocapture"]
fn performance_sse_batches() {
    use std::{collections::VecDeque, hint::black_box, time::Instant};

    for count in [1, 32, 256, 2048] {
        let line = "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"故事🙂\"},\"finish_reason\":null}]}\n\n";
        let bytes = line.repeat(count).into_bytes();
        let iterations = (8192 / count).max(16);
        let mut samples = Vec::new();
        for _ in 0..9 {
            let start = Instant::now();
            for _ in 0..iterations {
                let mut buffer = bytes.clone();
                let mut queue = VecDeque::new();
                let outcome = drain_sse_lines(&mut buffer, &mut queue);
                assert_eq!(outcome.parsed_chunks, count);
                assert!(buffer.is_empty());
                black_box(queue);
            }
            samples.push(start.elapsed().as_secs_f64() * 1e6 / iterations as f64);
        }
        samples.sort_by(f64::total_cmp);
        println!(
            "PERF sse events={count} bytes={} median_us={:.3}",
            bytes.len(),
            samples[4]
        );
    }
}

#[test]
fn parse_sse_data_line_rejects_empty_choices() {
    let err =
        parse_data_line(r#"data: {"choices":[]}"#).expect_err("empty choices should be rejected");

    let message = err.to_string();
    assert!(message.contains("choices"));
    assert!(message.contains("响应片段"));
}

#[test]
fn sse_batches_preserve_fragmented_unicode_errors_and_done() {
    let bytes = concat!(
        ": keepalive\r\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"故事🙂\"},\"finish_reason\":\"stop\"}]}\r\n\n",
        "data: {invalid}\n\n",
        "data: [DONE]\n\n",
        "data: {ignored}\n\n"
    ).as_bytes();
    for split in 0..=bytes.len() {
        let mut buffer = Vec::new();
        let mut queue = std::collections::VecDeque::new();
        let mut done = false;
        for part in [&bytes[..split], &bytes[split..]] {
            if done {
                break;
            }
            buffer.extend_from_slice(part);
            done = drain_sse_lines(&mut buffer, &mut queue).done;
        }
        assert!(done, "split={split}");
        assert!(buffer.is_empty());
        assert_eq!(queue.len(), 2);
        let chunk = queue.pop_front().unwrap().unwrap();
        assert_eq!(chunk.content.as_deref(), Some("故事🙂"));
        assert_eq!(chunk.finish_reason.as_deref(), Some("stop"));
        assert!(
            queue
                .pop_front()
                .unwrap()
                .unwrap_err()
                .to_string()
                .contains("JSON")
        );
    }
}

#[test]
fn parse_sse_data_line_emits_usage_only_empty_choices_chunk() {
    let chunk = parse_data_line(
        r#"data: {"id":"chatcmpl-test","choices":[],"usage":{"prompt_tokens":12,"completion_tokens":34,"total_tokens":46,"prompt_cache_hit_tokens":10,"prompt_cache_miss_tokens":2}}"#,
    )
    .expect("usage-only chunk should be emitted");

    assert!(chunk.content.is_none());
    assert!(chunk.reasoning_content.is_none());
    let usage = chunk.usage.expect("usage-only chunk should carry usage");
    assert_eq!(usage.prompt_tokens, 12);
    assert_eq!(usage.completion_tokens, 34);
    assert_eq!(usage.total_tokens, 46);
    assert_eq!(usage.prompt_cache_hit_tokens, Some(10));
    assert_eq!(usage.prompt_cache_miss_tokens, Some(2));
}

#[test]
fn parse_sse_data_line_keeps_usage_on_choice_chunk() {
    let chunk = parse_data_line(
        r#"data: {"id":"chatcmpl-test","choices":[{"index":0,"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":12,"completion_tokens":34,"total_tokens":46,"prompt_cache_hit_tokens":10,"prompt_cache_miss_tokens":2}}"#,
    )
    .expect("choice chunk with usage should parse");

    assert_eq!(chunk.finish_reason.as_deref(), Some("stop"));
    let usage = chunk.usage.expect("choice chunk should carry usage");
    assert_eq!(usage.prompt_tokens, 12);
    assert_eq!(usage.completion_tokens, 34);
    assert_eq!(usage.total_tokens, 46);
    assert_eq!(usage.prompt_cache_hit_tokens, Some(10));
    assert_eq!(usage.prompt_cache_miss_tokens, Some(2));
}

#[test]
fn parse_sse_data_line_rejects_empty_choices_with_upstream_error() {
    let err = parse_data_line(
        r#"data: {"choices":[],"error":{"message":"context length exceeded","code":"context_length_exceeded"}}"#,
    )
    .expect_err("empty choices with error should be rejected");

    let message = err.to_string();
    assert!(message.contains("context length exceeded"));
    assert!(message.contains("code=context_length_exceeded"));
}

#[test]
fn first_choice_reports_upstream_error_for_empty_choices() {
    let body = r#"{"id":"chatcmpl-test","choices":[],"error":{"message":"context length exceeded","type":"invalid_request_error","code":"context_length_exceeded"}}"#;
    let json = parse_response_json(body, "LLM API").expect("valid response json");
    let err = first_choice(&json, "choices", Some(body)).expect_err("empty choices should fail");

    let message = err.to_string();
    assert!(message.contains("choices"));
    assert!(message.contains("context length exceeded"));
    assert!(message.contains("type=invalid_request_error"));
    assert!(message.contains("code=context_length_exceeded"));
    assert!(message.contains("chatcmpl-test"));
}

#[test]
fn first_choice_reports_top_level_message_for_empty_choices() {
    let body = r#"{"choices":[],"message":"content filtered by upstream service","code":"content_filter"}"#;
    let json = parse_response_json(body, "LLM API").expect("valid response json");
    let err = first_choice(&json, "choices", Some(body)).expect_err("empty choices should fail");

    let message = err.to_string();
    assert!(message.contains("content filtered by upstream service"));
    assert!(message.contains("code=content_filter"));
    assert!(message.contains("响应片段"));
}

#[test]
fn payment_required_status_is_configuration_error() {
    let body = r#"{"error":{"message":"Insufficient Balance","type":"unknown_error","code":"invalid_request_error"}}"#;
    let err = llm_api_status_error(StatusCode::PAYMENT_REQUIRED, body);

    let message = err.to_string();
    assert!(matches!(err, AppError::ConfigError(_)));
    assert!(message.contains("余额不足"));
    assert!(message.contains("Insufficient Balance"));
    assert!(!message.contains("内部错误"));
}

#[test]
fn cloudflare_524_explains_first_byte_timeout_and_streaming_fix() {
    let status = StatusCode::from_u16(524).expect("524 is a valid extension status");
    let err = llm_api_status_error(status, "error code: 524");

    let message = err.to_string();
    assert!(matches!(err, AppError::LlmError(_)));
    assert!(message.contains("上游代理等待模型响应超时"));
    assert!(message.contains("流式调用"));
}

#[test]
fn provider_status_error_preserves_upstream_correlation_ids() {
    let err = llm_api_status_error_with_context(
        StatusCode::BAD_GATEWAY,
        "error code: 502",
        "cf-ray=abc-xyz, x-request-id=req-123",
    );

    let message = err.to_string();
    assert!(message.contains("error code: 502"));
    assert!(message.contains("cf-ray=abc-xyz"));
    assert!(message.contains("x-request-id=req-123"));
}

#[test]
fn extra_body_reject_reserved_keys() {
    let err = normalize_extra_body(Some(json!({
        "model": "override"
    })))
    .expect_err("reserved request option key should be rejected");

    assert!(err.to_string().contains("系统保留字段"));
}

#[test]
fn extra_body_reject_response_format_as_request_contract() {
    let err = normalize_extra_body(Some(json!({
        "response_format": { "type": "json_object" }
    })))
    .expect_err("response_format is controlled per request");

    assert!(err.to_string().contains("系统保留字段"));
}

#[test]
fn extra_body_accept_provider_extension_fields() {
    let options = normalize_extra_body(Some(json!({
        "reasoning_effort": "low"
    })))
    .expect("provider extension field should be accepted")
    .expect("non-empty options");

    assert_eq!(options["reasoning_effort"], "low");
}

#[test]
fn connect_timeout_is_derived_from_llm_timeout_with_bounds() {
    assert_eq!(normalized_connect_timeout_secs(1), MIN_CONNECT_TIMEOUT_SECS);
    assert_eq!(normalized_connect_timeout_secs(30), 30);
    assert_eq!(
        normalized_connect_timeout_secs(300),
        MAX_CONNECT_TIMEOUT_SECS
    );
}

#[test]
fn non_timeout_request_failure_is_an_llm_error() {
    let error = reqwest::Client::new()
        .get("not a valid URL")
        .build()
        .expect_err("invalid URL should fail");

    let error = request_error("LLM API", error, 30, 10, std::time::Duration::ZERO);

    assert!(matches!(error, AppError::LlmError(_)));
}

#[test]
fn provider_uses_derived_connect_timeout() {
    let provider =
        HttpLlmProvider::new_with_timeout("https://example.test", "deepseek-chat", None, 300);

    assert_eq!(provider.timeout_secs, 300);
    assert_eq!(provider.connect_timeout_secs, MAX_CONNECT_TIMEOUT_SECS);
}

#[test]
fn request_uses_configured_large_model_output_cap() {
    let provider = HttpLlmProvider::new_with_timeout_options_and_capabilities(
        "https://example.test",
        "gpt-test",
        None,
        120,
        None,
        ModelCapabilities {
            max_context_tokens: 1_048_576,
            max_output_tokens: 393_216,
        },
        a4n_test_support::provider_http::http_client(
            "custom-chat-completions",
            "https://example.test",
        )
        .into_inner(),
    )
    .expect("provider should accept model capabilities");
    let request = ChatRequest::system_user("system", "user", None, None);

    let body = request_body_json(provider.build_request(&request, false));

    assert_eq!(body["max_tokens"], json!(393_216));
}

#[test]
fn stream_request_includes_usage_only_when_requested() {
    let provider =
        HttpLlmProvider::new_with_timeout("https://example.test", "deepseek-chat", None, 120);
    let base_request = ChatRequest::system_user("system", "user", Some(0.2), None);

    let without_usage = request_body_json(provider.build_request(&base_request, true));
    assert_eq!(without_usage["stream"], json!(true));
    assert!(without_usage.get("stream_options").is_none());

    let with_usage =
        request_body_json(provider.build_request(&base_request.with_stream_usage(), true));
    assert_eq!(with_usage["stream"], json!(true));
    assert_eq!(with_usage["stream_options"]["include_usage"], json!(true));
}

#[test]
fn stream_request_usage_merges_existing_stream_options() {
    let provider = HttpLlmProvider::new_with_timeout_and_options(
        "https://example.test",
        "deepseek-chat",
        None,
        120,
        Some(json!({
            "stream_options": {
                "existing_provider_option": "kept"
            }
        })),
    )
    .expect("provider options should be accepted");
    let request = ChatRequest::system_user("system", "user", Some(0.2), None).with_stream_usage();

    let body = request_body_json(provider.build_request(&request, true));
    assert_eq!(body["stream_options"]["include_usage"], json!(true));
    assert_eq!(
        body["stream_options"]["existing_provider_option"],
        json!("kept")
    );
}

#[test]
fn request_marks_stable_system_prefixes_for_cache_reuse() {
    let provider =
        HttpLlmProvider::new_with_timeout("https://example.test", "proxy-alias", None, 120);
    let mut request = ChatRequest::new(
        vec![
            ChatMessage::system("stable session"),
            ChatMessage::system("stable shared context"),
            ChatMessage::user("dynamic user"),
        ],
        None,
        None,
    );
    request.cache_scope_key = Some("a4n:workflow_run:299".to_string());
    request
        .add_cache_breakpoint(0, "stable session".len())
        .unwrap();
    request
        .add_cache_breakpoint(1, "stable shared context".len())
        .unwrap();

    let body = request_body_json(provider.build_request(&request, true));
    assert_eq!(body["prompt_cache_key"], json!("a4n:workflow_run:299"));
    assert_eq!(body["messages"][0]["content"][0]["text"], "stable session");
    assert_eq!(
        body["messages"][0]["content"][0]["prompt_cache_breakpoint"]["mode"],
        "explicit"
    );
    assert_eq!(
        body["messages"][1]["content"][0]["text"],
        "stable shared context"
    );
    assert_eq!(
        body["messages"][1]["content"][0]["prompt_cache_breakpoint"]["mode"],
        "explicit"
    );
    assert_eq!(body["messages"][2]["content"], "dynamic user");
    assert!(body.get("prompt_cache_options").is_none());
}

#[test]
fn request_marks_the_manifest_stable_prefix_before_dynamic_user_content() {
    let provider =
        HttpLlmProvider::new_with_timeout("https://example.test", "proxy-alias", None, 120);
    let mut request = ChatRequest::system_user(
        "stable session",
        "[稳定上下文]\nshared chapter\n\n[当前任务]\npage 2",
        None,
        None,
    );
    request.cache_scope_key = Some("a4n:workflow_run:299:prefix:abc".to_string());
    request
        .add_cache_breakpoint(0, "stable session".len())
        .unwrap();
    request
        .add_cache_breakpoint(1, "[稳定上下文]\nshared chapter".len())
        .unwrap();

    let body = request_body_json(provider.build_request(&request, true));
    assert_eq!(
        body["messages"][1]["content"][0]["text"],
        "[稳定上下文]\nshared chapter"
    );
    assert_eq!(
        body["messages"][1]["content"][0]["prompt_cache_breakpoint"]["mode"],
        "explicit"
    );
    assert_eq!(
        body["messages"][1]["content"][1]["text"],
        "\n\n[当前任务]\npage 2"
    );
    assert_eq!(body["messages"][0]["content"][0]["text"], "stable session");
    assert_eq!(
        body["messages"][0]["content"][0]["prompt_cache_breakpoint"]["mode"],
        "explicit"
    );
}

#[test]
fn request_includes_json_response_format_when_requested() {
    let provider =
        HttpLlmProvider::new_with_timeout("https://example.test", "deepseek-chat", None, 120);
    let request =
        ChatRequest::system_user("system", "user", Some(0.2), None).with_json_response_format();

    let body = request_body_json(provider.build_request(&request, false));
    assert_eq!(body["response_format"]["type"], json!("json_object"));
}

#[test]
fn parse_sse_data_line_requires_choice_index() {
    let err = parse_data_line(r#"data: {"choices":[{"delta":{"content":"x"}}]}"#)
        .expect_err("missing index should be rejected");

    assert!(err.to_string().contains("choices[0].index"));
}

#[test]
fn parse_response_json_includes_body_preview_on_invalid_json() {
    let err = parse_response_json("<html>bad gateway</html>", "LLM API")
        .expect_err("invalid json should include response preview");

    let message = err.to_string();
    assert!(message.contains("解析LLM API响应 JSON 失败"));
    assert!(message.contains("<html>bad gateway</html>"));
}

#[test]
fn usage_info_accepts_complete_usage() {
    let usage = usage_info_from_json(&json!({
        "prompt_tokens": 3,
        "completion_tokens": 5,
        "total_tokens": 8
    }))
    .expect("complete usage");

    assert_eq!(usage.prompt_tokens, 3);
    assert_eq!(usage.completion_tokens, 5);
    assert_eq!(usage.total_tokens, 8);
    assert_eq!(usage.prompt_cache_hit_tokens, None);
    assert_eq!(usage.prompt_cache_miss_tokens, None);
}

#[test]
fn usage_info_accepts_deepseek_cache_fields() {
    let usage = usage_info_from_json(&json!({
        "prompt_tokens": 100,
        "completion_tokens": 20,
        "total_tokens": 120,
        "prompt_cache_hit_tokens": 80,
        "prompt_cache_miss_tokens": 20
    }))
    .expect("deepseek usage");

    assert_eq!(usage.prompt_tokens, 100);
    assert_eq!(usage.prompt_cache_hit_tokens, Some(80));
    assert_eq!(usage.prompt_cache_miss_tokens, Some(20));
}

#[test]
fn usage_info_accepts_openai_cached_tokens_detail() {
    let usage = usage_info_from_json(&json!({
        "prompt_tokens": 100,
        "completion_tokens": 20,
        "total_tokens": 120,
        "prompt_tokens_details": {
            "cached_tokens": 75
        }
    }))
    .expect("openai usage");

    assert_eq!(usage.prompt_cache_hit_tokens, Some(75));
    assert_eq!(usage.prompt_cache_miss_tokens, Some(25));
}

#[test]
fn usage_info_rejects_cache_hits_above_prompt_tokens() {
    let err = usage_info_from_json(&json!({
        "prompt_tokens": 100,
        "completion_tokens": 20,
        "total_tokens": 120,
        "prompt_tokens_details": {
            "cached_tokens": 101
        }
    }))
    .expect_err("cache hit count above prompt tokens must be visible");

    assert!(
        err.to_string()
            .contains("缓存命中 token 数超过 prompt token 数")
    );
}

#[test]
fn usage_info_requires_all_token_fields() {
    let err = usage_info_from_json(&json!({
        "prompt_tokens": 3,
        "total_tokens": 8
    }))
    .expect_err("missing completion token count should be rejected");

    assert!(err.to_string().contains("usage.completion_tokens"));
}
