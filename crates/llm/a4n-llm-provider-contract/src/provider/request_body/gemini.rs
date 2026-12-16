use std::collections::HashMap;

use a4n_error::AppError;
use serde_json::{Map, Value, json};

use super::super::{ChatRequest, MessageRole};
use super::{function_definition, required_string};

pub(super) fn request_body(
    request: &ChatRequest,
    mut body: Map<String, Value>,
    max_output_tokens: usize,
) -> Result<Value, AppError> {
    let mut contents = Vec::<Value>::new();
    let mut system = Vec::new();
    let mut call_names = HashMap::new();
    let vision_message_index = request.vision_input_message_index()?;
    for (index, message) in request.messages.iter().enumerate() {
        if matches!(message.role, MessageRole::System) {
            system.push(json!({"text": message.content}));
            continue;
        }
        let mut parts = Vec::new();
        if matches!(message.role, MessageRole::Tool) {
            let id = message
                .tool_call_id
                .as_deref()
                .ok_or_else(|| AppError::InvalidArgument("工具结果缺少 tool_call_id".into()))?;
            let (name, native_id) = call_names.get(id).ok_or_else(|| {
                AppError::InvalidArgument(format!("Gemini 工具结果找不到调用: {id}"))
            })?;
            let mut response = json!({"name": name, "response": {"output": message.content}});
            if let Some(id) = native_id {
                response["id"] = json!(id);
            }
            parts.push(json!({"functionResponse": response}));
        } else {
            if !message.content.is_empty() {
                parts.push(json!({"text": message.content}));
            }
            if Some(index) == vision_message_index {
                for image in &request.vision_images {
                    if !image.media_type.starts_with("image/") || image.data_base64.is_empty() {
                        return Err(AppError::InvalidArgument("视觉输入图片数据无效".into()));
                    }
                    parts.push(json!({
                        "inlineData": {
                            "mimeType": image.media_type,
                            "data": image.data_base64
                        }
                    }));
                }
            }
            for call in message.tool_calls.as_deref().unwrap_or_default() {
                let meta = call
                    .provider_metadata
                    .as_ref()
                    .and_then(|meta| meta.get("gemini"));
                let native_id = meta
                    .and_then(|meta| meta.get("id"))
                    .filter(|id| !id.is_null())
                    .map(|id| required_string(id, "gemini.id"))
                    .transpose()?;
                let mut function = json!({"name": call.name, "args": call.arguments});
                if let Some(id) = native_id {
                    function["id"] = json!(id);
                }
                let mut part = json!({"functionCall": function});
                if let Some(signature) = meta
                    .and_then(|meta| meta.get("thought_signature"))
                    .filter(|signature| !signature.is_null())
                {
                    part["thoughtSignature"] =
                        json!(required_string(signature, "gemini.thought_signature")?);
                }
                call_names.insert(call.id.as_str(), (call.name.as_str(), native_id));
                parts.push(part);
            }
        }
        if parts.is_empty() {
            return Err(AppError::InvalidArgument("Gemini 消息内容不能为空".into()));
        }
        let role = if matches!(message.role, MessageRole::Assistant) {
            "model"
        } else {
            "user"
        };
        if let Some(last) = contents.last_mut().filter(|item| item["role"] == role) {
            last["parts"].as_array_mut().unwrap().extend(parts);
        } else {
            contents.push(json!({"role": role, "parts": parts}));
        }
    }
    body.insert("contents".into(), json!(contents));
    if !system.is_empty() {
        body.insert("systemInstruction".into(), json!({"parts": system}));
    }
    let mut config = match body.remove("generationConfig") {
        Some(Value::Object(config)) => config,
        None => Map::new(),
        Some(_) => {
            return Err(AppError::InvalidArgument(
                "Gemini generationConfig 必须是对象".into(),
            ));
        }
    };
    for key in [
        "temperature",
        "maxOutputTokens",
        "stopSequences",
        "responseMimeType",
        "responseSchema",
        "responseJsonSchema",
        "candidateCount",
    ] {
        if config.contains_key(key) {
            return Err(AppError::InvalidArgument(format!(
                "Gemini generationConfig 不能覆盖系统字段 {key}"
            )));
        }
    }
    if let Some(value) = request.temperature {
        config.insert("temperature".into(), json!(value));
    }
    config.insert(
        "maxOutputTokens".into(),
        json!(request.max_tokens.unwrap_or(max_output_tokens)),
    );
    if let Some(value) = &request.stop_sequences {
        config.insert("stopSequences".into(), json!(value));
    }
    if let Some(format) = &request.response_format {
        match (&*format.r#type, &format.json_schema) {
            ("json_object", None) => {}
            ("json_schema", Some(schema)) => {
                config.insert("responseJsonSchema".into(), schema.schema.clone());
            }
            _ => {
                return Err(AppError::InvalidArgument(
                    "Gemini 输出格式与 schema 不一致".into(),
                ));
            }
        }
        config.insert("responseMimeType".into(), json!("application/json"));
    }
    if !config.is_empty() {
        body.insert("generationConfig".into(), Value::Object(config));
    }
    if let Some(tools) = &request.tools {
        let functions = tools
            .iter()
            .map(|tool| {
                let function = function_definition(tool)?;
                let mut output = json!({"name": function["name"]});
                if let Some(description) = function.get("description") {
                    output["description"] = description.clone();
                }
                if let Some(parameters) = function.get("parameters") {
                    output["parametersJsonSchema"] = parameters.clone();
                }
                Ok(output)
            })
            .collect::<Result<Vec<_>, AppError>>()?;
        body.insert("tools".into(), json!([{"functionDeclarations": functions}]));
    }
    if let Some(choice) = request.tool_choice.as_deref() {
        let config = match choice {
            "auto" => json!({"mode": "AUTO"}),
            "none" => json!({"mode": "NONE"}),
            "required" => json!({"mode": "ANY"}),
            name => json!({"mode": "ANY", "allowedFunctionNames": [name]}),
        };
        body.insert(
            "toolConfig".into(),
            json!({"functionCallingConfig": config}),
        );
    }
    Ok(Value::Object(body))
}
