use a4n_error::AppError;
use serde_json::{Map, Value, json};

use super::super::{ChatRequest, MessageRole};
use super::cache::{apply_openai_cache_options, openai_content_with_images};

#[derive(serde::Serialize)]
struct OpenAiMessage {
    role: String,
    content: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_content: Option<String>,
}

fn insert_optional<T: serde::Serialize>(
    body: &mut Map<String, Value>,
    key: &str,
    value: Option<T>,
) {
    if let Some(value) = value {
        body.insert(key.to_string(), json!(value));
    }
}

pub(super) fn request_body(
    request: &ChatRequest,
    model: &str,
    mut body: Map<String, Value>,
    max_output_tokens: usize,
    replay_reasoning: bool,
) -> Result<Value, AppError> {
    let messages: Vec<OpenAiMessage> = request
        .messages
        .iter()
        .enumerate()
        .map(|(index, message)| {
            Ok(OpenAiMessage {
                role: match message.role {
                    MessageRole::System => "system".into(),
                    MessageRole::User => "user".into(),
                    MessageRole::Assistant => "assistant".into(),
                    MessageRole::Tool => "tool".into(),
                },
                content: openai_content_with_images(request, index, "text", "image_url")?,
                tool_calls: message.tool_calls.as_ref().map(|tool_calls| {
                    tool_calls
                        .iter()
                        .map(|tool_call| {
                            json!({
                                "id": tool_call.id,
                                "type": "function",
                                "function": {
                                    "name": tool_call.name,
                                    "arguments": tool_call.arguments.to_string()
                                }
                            })
                        })
                        .collect()
                }),
                tool_call_id: message.tool_call_id.clone(),
                // Thinking-mode tools require the field even when the
                // provider chose a tool without emitting any reasoning.
                reasoning_content: (replay_reasoning
                    && message
                        .tool_calls
                        .as_ref()
                        .is_some_and(|calls| !calls.is_empty()))
                .then(|| {
                    message
                        .tool_calls
                        .as_ref()
                        .and_then(|calls| calls.first())
                        .and_then(|call| call.provider_metadata.as_ref())
                        .and_then(|metadata| metadata.get("reasoning_content"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string()
                }),
            })
        })
        .collect::<Result<_, AppError>>()?;

    body.insert("model".into(), Value::String(model.to_string()));
    body.insert("messages".into(), json!(messages));
    body.insert("n".into(), json!(1));
    let model = model.rsplit('/').next().unwrap_or(model);
    let o_series = matches!(model.split('-').next(), Some("o1" | "o3" | "o4"));
    let gpt6_reasoning = model.starts_with("gpt-6");
    // Reasoning models use a completion budget and reject generic sampling temperature.
    if !o_series && !gpt6_reasoning {
        insert_optional(&mut body, "temperature", request.temperature);
    }
    body.insert(
        if o_series || gpt6_reasoning {
            "max_completion_tokens"
        } else {
            "max_tokens"
        }
        .to_string(),
        json!(request.max_tokens.unwrap_or(max_output_tokens)),
    );
    apply_openai_cache_options(request, &mut body)?;
    insert_optional(
        &mut body,
        "response_format",
        request.response_format.as_ref(),
    );
    insert_optional(&mut body, "tools", request.tools.as_ref());
    insert_optional(&mut body, "tool_choice", request.tool_choice.as_deref());
    insert_optional(&mut body, "stop", request.stop_sequences.as_ref());
    body.insert("stream".into(), Value::Bool(true));
    if request.stream_include_usage {
        enable_stream_usage(&mut body);
    }

    Ok(Value::Object(body))
}

fn enable_stream_usage(body: &mut Map<String, Value>) {
    match body.get_mut("stream_options") {
        Some(Value::Object(options)) => {
            options.insert("include_usage".to_string(), Value::Bool(true));
        }
        _ => {
            body.insert(
                "stream_options".to_string(),
                json!({ "include_usage": true }),
            );
        }
    }
}
