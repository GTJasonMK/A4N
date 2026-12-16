use a4n_error::AppError;
use serde_json::{Map, Value, json};

use super::super::{ChatRequest, MessageRole};

pub(super) fn request_body(
    request: &ChatRequest,
    model: &str,
    mut body: Map<String, Value>,
    max_output_tokens: usize,
) -> Result<Value, AppError> {
    body.insert("model".into(), json!(model));
    body.insert(
        "max_tokens".into(),
        json!(request.max_tokens.unwrap_or(max_output_tokens)),
    );
    body.insert("stream".into(), Value::Bool(true));
    if let Some(temperature) = request.temperature {
        body.insert("temperature".into(), json!(temperature));
    }
    if let Some(stop) = &request.stop_sequences {
        body.insert("stop_sequences".into(), json!(stop));
    }

    let mut system = Vec::new();
    for (index, message) in request.messages.iter().enumerate() {
        if !matches!(message.role, MessageRole::System) || message.content.is_empty() {
            continue;
        }
        let mut blocks = anthropic_text_blocks(request, index)?;
        if !system.is_empty()
            && let Some(first) = blocks.first_mut()
        {
            first["text"] = json!(format!("\n\n{}", first["text"].as_str().unwrap()));
        }
        system.extend(blocks);
    }
    if request.response_format.is_some() {
        let separator = if system.is_empty() { "" } else { "\n\n" };
        system.push(json!({"type": "text", "text": format!("{separator}Return only one valid JSON value. Do not wrap it in Markdown fences or add explanatory text.")}));
    }
    if let Some(schema) = request
        .response_format
        .as_ref()
        .and_then(|format| format.json_schema.as_ref())
    {
        body.insert(
            "output_config".into(),
            json!({"format": {"type": "json_schema", "schema": schema.schema}}),
        );
    }
    if !system.is_empty() {
        body.insert("system".into(), Value::Array(system));
    }

    body.insert("messages".into(), anthropic_messages(request)?);
    if let Some(tools) = &request.tools {
        body.insert("tools".into(), anthropic_tools(tools)?);
    }
    if let Some(choice) = request.tool_choice.as_deref() {
        body.insert("tool_choice".into(), anthropic_tool_choice(choice));
    }
    Ok(Value::Object(body))
}

fn anthropic_text_blocks(request: &ChatRequest, index: usize) -> Result<Vec<Value>, AppError> {
    Ok(request
        .cached_text_parts(index)?
        .into_iter()
        .map(|(text, cached)| {
            let mut block = json!({"type": "text", "text": text});
            if cached {
                block["cache_control"] = json!({"type": "ephemeral"});
            }
            block
        })
        .collect())
}

fn anthropic_messages(request: &ChatRequest) -> Result<Value, AppError> {
    let mut output = Vec::new();
    for (index, message) in request.messages.iter().enumerate() {
        if matches!(message.role, MessageRole::System) {
            continue;
        }
        match message.role {
            MessageRole::User => output.push(json!({
                "role": "user",
                "content": anthropic_content_blocks(request, index)?
            })),
            MessageRole::Assistant => {
                let mut blocks = Vec::new();
                if !message.content.is_empty() {
                    blocks.extend(anthropic_text_blocks(request, index)?);
                }
                if let Some(calls) = &message.tool_calls {
                    blocks.extend(calls.iter().map(|call| json!({
                        "type": "tool_use", "id": call.id, "name": call.name, "input": call.arguments
                    })));
                }
                output.push(json!({"role": "assistant", "content": blocks}));
            }
            MessageRole::Tool => {
                let id = message.tool_call_id.as_deref().ok_or_else(|| {
                    AppError::InvalidArgument("Anthropic tool消息缺少 tool_call_id".to_string())
                })?;
                let parts = request.cached_text_parts(index)?;
                if parts.len() > 1 {
                    return Err(AppError::InvalidArgument(
                        "Anthropic 工具结果只支持完整块缓存断点".into(),
                    ));
                }
                let mut block =
                    json!({"type": "tool_result", "tool_use_id": id, "content": message.content});
                if parts[0].1 {
                    block["cache_control"] = json!({"type": "ephemeral"});
                }
                output.push(json!({"role": "user", "content": [block]}));
            }
            MessageRole::System => unreachable!(),
        }
    }
    Ok(Value::Array(output))
}

fn anthropic_content_blocks(request: &ChatRequest, index: usize) -> Result<Vec<Value>, AppError> {
    let mut blocks = anthropic_text_blocks(request, index)?;
    if request.vision_input_message_index()? != Some(index) {
        return Ok(blocks);
    }
    for image in &request.vision_images {
        if !image.media_type.starts_with("image/") || image.data_base64.is_empty() {
            return Err(AppError::InvalidArgument("视觉输入图片数据无效".into()));
        }
        blocks.push(json!({
            "type": "image",
            "source": {
                "type": "base64",
                "media_type": image.media_type,
                "data": image.data_base64
            }
        }));
    }
    Ok(blocks)
}

fn anthropic_tools(tools: &[Value]) -> Result<Value, AppError> {
    tools
        .iter()
        .map(|tool| {
            let function = tool.get("function").unwrap_or(tool);
            let name = function.get("name").and_then(Value::as_str).ok_or_else(|| {
                AppError::InvalidArgument("LLM tool缺少 function.name".to_string())
            })?;
            Ok(json!({
                "name": name,
                "description": function.get("description").cloned().unwrap_or(Value::Null),
                "input_schema": function.get("parameters").cloned().unwrap_or_else(|| json!({"type": "object"}))
            }))
        })
        .collect::<Result<Vec<_>, AppError>>()
        .map(Value::Array)
}

fn anthropic_tool_choice(choice: &str) -> Value {
    match choice {
        "auto" => json!({"type": "auto"}),
        "required" => json!({"type": "any"}),
        "none" => json!({"type": "none"}),
        name => json!({"type": "tool", "name": name}),
    }
}
