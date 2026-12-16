use a4n_error::AppError;
use serde_json::{Map, Value, json};

use super::super::{ChatRequest, MessageRole};
use super::cache::{apply_openai_cache_options, openai_content_with_images};
use super::function_definition;

pub(super) fn request_body(
    request: &ChatRequest,
    model: &str,
    mut body: Map<String, Value>,
    max_output_tokens: usize,
) -> Result<Value, AppError> {
    if request
        .stop_sequences
        .as_ref()
        .is_some_and(|stop| !stop.is_empty())
    {
        return Err(AppError::InvalidArgument(
            "Responses API 不支持 stop_sequences".into(),
        ));
    }
    let mut input = Vec::new();
    for (index, message) in request.messages.iter().enumerate() {
        if matches!(message.role, MessageRole::Tool) {
            let call_id = message
                .tool_call_id
                .as_deref()
                .filter(|id| !id.is_empty())
                .ok_or_else(|| AppError::InvalidArgument("工具结果缺少 tool_call_id".into()))?;
            input.push(json!({"type": "function_call_output", "call_id": call_id, "output": openai_content_with_images(request, index, "input_text", "input_image")?}));
            continue;
        }
        let calls = message.tool_calls.as_deref().unwrap_or_default();
        for call in calls {
            if let Some(reasoning) = call
                .provider_metadata
                .as_ref()
                .and_then(|meta| meta.get("responses_reasoning"))
            {
                let items = reasoning.as_array().ok_or_else(|| {
                    AppError::InvalidArgument("Responses reasoning 必须是数组".into())
                })?;
                if items.iter().any(|item| item["type"] != "reasoning") {
                    return Err(AppError::InvalidArgument(
                        "Responses reasoning 包含非 reasoning 项".into(),
                    ));
                }
                input.extend(items.iter().cloned());
            }
        }
        if !message.content.is_empty() || calls.is_empty() {
            let kind = if matches!(message.role, MessageRole::Assistant) {
                "output_text"
            } else {
                "input_text"
            };
            input.push(json!({"role": message.role, "content": openai_content_with_images(request, index, kind, "input_image")?}));
        }
        for call in calls {
            input.push(
                json!({"type": "function_call", "call_id": call.id, "name": call.name,
                "arguments": serde_json::to_string(&call.arguments)?}),
            );
        }
    }
    body.insert("model".into(), json!(model));
    body.insert("input".into(), json!(input));
    body.insert("stream".into(), json!(true));
    // A4N owns conversation persistence. Keep reasoning replayable without
    // introducing a second, provider-hosted conversation state.
    body.insert("store".into(), json!(false));
    body.insert("include".into(), json!(["reasoning.encrypted_content"]));
    body.insert(
        "max_output_tokens".into(),
        json!(request.max_tokens.unwrap_or(max_output_tokens)),
    );
    // GPT-6 reasoning defaults reject temperature; the model guide requires the
    // reasoning completion budget instead.
    if !model
        .rsplit('/')
        .next()
        .unwrap_or(model)
        .starts_with("gpt-6")
    {
        if let Some(value) = request.temperature {
            body.insert("temperature".into(), json!(value));
        }
    }
    if let Some(format) = &request.response_format {
        let output_format = match (&*format.r#type, &format.json_schema) {
            ("json_object", None) => json!({"type": "json_object"}),
            ("json_schema", Some(schema)) => json!({
                "type": "json_schema", "name": schema.name,
                "schema": schema.schema, "strict": schema.strict,
            }),
            _ => {
                return Err(AppError::InvalidArgument(
                    "Responses 输出格式与 schema 不一致".into(),
                ));
            }
        };
        body.insert("text".into(), json!({"format": output_format}));
    }
    apply_openai_cache_options(request, &mut body)?;
    if let Some(tools) = &request.tools {
        let tools = tools
            .iter()
            .map(|tool| {
                let mut function = function_definition(tool)?.as_object().unwrap().clone();
                function.insert("type".into(), json!("function"));
                // Preserve the existing, non-strict Chat tool schemas. Responses
                // defaults to strict mode, which changes optional-field semantics.
                function.entry("strict").or_insert(json!(false));
                Ok(Value::Object(function))
            })
            .collect::<Result<Vec<_>, AppError>>()?;
        body.insert("tools".into(), json!(tools));
    }
    if let Some(choice) = &request.tool_choice {
        let choice = match choice.as_str() {
            "auto" | "none" | "required" => json!(choice),
            name => json!({"type": "function", "name": name}),
        };
        body.insert("tool_choice".into(), choice);
    }
    Ok(Value::Object(body))
}
