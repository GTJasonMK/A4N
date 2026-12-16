//! Serialized response contracts for the LLM sidecar.
//!
//! Provider implementations, LLM domain types, and HTTP transport stay outside
//! this crate so clients can depend on the wire shape alone.

pub use a4n_provider_access_contract::{ModelModality, ProviderExecutionIdentity};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

pub use a4n_service_protocol::{LLM_CHAT_CAPABILITY_VERSION, LLM_SERVICE_NAME};
pub const LLM_SERVICE_ADDR_ENV: &str = "A4N_LLM_GATEWAY_ADDR";
pub const LLM_SERVICE_DEFAULT_ADDR: &str = "127.0.0.1:47642";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LlmGatewayProviderConfig {
    pub identity: ProviderExecutionIdentity,
    pub base_url: String,
    pub model: String,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub api_key: Option<String>,
    pub timeout_secs: u64,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub extra_body_json: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum LlmMessageRole {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LlmToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_index: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_metadata: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LlmChatMessage {
    pub role: LlmMessageRole,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<LlmToolCall>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct LlmPromptCacheBreakpoint {
    pub message_index: usize,
    pub byte_offset: usize,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LlmPromptCacheMode {
    Explicit,
    Implicit,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LlmResponseFormat {
    pub r#type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub json_schema: Option<LlmJsonSchema>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LlmJsonSchema {
    pub name: String,
    pub schema: Value,
    pub strict: bool,
}

impl LlmResponseFormat {
    pub fn validate(&self) -> Result<(), String> {
        match (self.r#type.as_str(), self.json_schema.as_ref()) {
            ("json_object", None) => Ok(()),
            ("json_schema", Some(schema)) => {
                Self::json_schema(&schema.name, schema.schema.clone(), schema.strict).map(|_| ())
            }
            _ => Err("LLM 输出格式与 schema 不一致".into()),
        }
    }

    pub fn json_object() -> Self {
        Self {
            r#type: "json_object".into(),
            json_schema: None,
        }
    }

    pub fn json_schema(
        name: impl Into<String>,
        schema: Value,
        strict: bool,
    ) -> Result<Self, String> {
        let name = name.into();
        if name.is_empty()
            || name.len() > 64
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        {
            return Err("输出 schema 名称必须为 1 至 64 个字母、数字、下划线或连字符".into());
        }
        if schema.get("type").and_then(Value::as_str) != Some("object") {
            return Err("结构化输出 schema 根类型必须是 object".into());
        }
        Ok(Self {
            r#type: "json_schema".into(),
            json_schema: Some(LlmJsonSchema {
                name,
                schema,
                strict,
            }),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LlmChatRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_definition: Option<a4n_prompt_value_contract::prompt::PromptDefinition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protected_output_contract: Option<Value>,
    pub messages: Vec<LlmChatMessage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vision_images: Vec<LlmChatImage>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_format: Option<LlmResponseFormat>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub stream_include_usage: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_scope_key: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cache_breakpoints: Vec<LlmPromptCacheBreakpoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_mode: Option<LlmPromptCacheMode>,
    pub tools: Option<Vec<Value>>,
    pub tool_choice: Option<String>,
    pub stop_sequences: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LlmChatImage {
    pub media_type: String,
    pub data_base64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LlmGatewayPayload<T> {
    pub provider: LlmGatewayProviderConfig,
    pub request: T,
}

pub type LlmProbePayload<T> = LlmGatewayPayload<T>;

pub type LlmStreamUsage = LlmProbeUsage;
pub type LlmStreamToolCall = LlmToolCall;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LlmStreamChunk {
    pub content: Option<String>,
    pub reasoning_content: Option<String>,
    pub tool_calls: Option<Vec<LlmStreamToolCall>>,
    pub finish_reason: Option<String>,
    pub index: u32,
    pub usage: Option<LlmStreamUsage>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LlmProbeOutput {
    pub response_preview: String,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub usage: Option<LlmProbeUsage>,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub finish_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LlmProbeUsage {
    pub prompt_tokens: usize,
    pub completion_tokens: usize,
    pub total_tokens: usize,
    pub prompt_cache_hit_tokens: Option<usize>,
    pub prompt_cache_miss_tokens: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_cache_write_tokens: Option<usize>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn deserialize_required_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

#[cfg(test)]
mod tests {
    use super::{
        LlmChatMessage, LlmChatRequest, LlmGatewayPayload, LlmGatewayProviderConfig,
        LlmMessageRole, LlmProbeOutput, LlmProbeUsage, LlmPromptCacheBreakpoint,
        LlmPromptCacheMode, LlmResponseFormat, LlmStreamChunk, LlmStreamToolCall,
    };
    use serde_json::{Value, json};

    fn usage() -> LlmProbeUsage {
        LlmProbeUsage {
            prompt_tokens: 2,
            completion_tokens: 3,
            total_tokens: 5,
            prompt_cache_hit_tokens: None,
            prompt_cache_miss_tokens: None,
            prompt_cache_write_tokens: None,
        }
    }

    #[test]
    fn gateway_provider_config_rejects_unknown_fields() {
        let error = serde_json::from_value::<LlmGatewayProviderConfig>(json!({
            "provider": "openai",
            "base_url": "https://example.invalid/v1",
            "model": "test",
            "api_key": null,
            "timeout_secs": 30,
            "extra_body_json": null,
            "legacy_field": true
        }))
        .expect_err("unknown provider config fields must fail at the sidecar boundary");

        assert!(error.to_string().contains("legacy_field"));
    }

    #[test]
    fn gateway_provider_config_requires_nullable_fields_to_be_present() {
        for config in [
            json!({
                "provider": "openai",
                "base_url": "https://example.invalid/v1",
                "model": "test",
                "timeout_secs": 30,
                "extra_body_json": null
            }),
            json!({
                "provider": "openai",
                "base_url": "https://example.invalid/v1",
                "model": "test",
                "api_key": null,
                "timeout_secs": 30
            }),
        ] {
            serde_json::from_value::<LlmGatewayProviderConfig>(config)
                .expect_err("provider config must keep explicit nullable fields");
        }
    }

    #[test]
    fn gateway_payload_requires_request_and_rejects_unknown_fields() {
        let error = serde_json::from_value::<LlmGatewayPayload<Value>>(json!({
            "provider": {
                "provider": "openai",
                "base_url": "https://example.invalid/v1",
                "model": "test",
                "api_key": null,
                "timeout_secs": 30,
                "extra_body_json": null
            },
            "request": {},
            "legacy_field": true
        }))
        .expect_err("unknown gateway payload fields must fail at the sidecar boundary");
        assert!(error.to_string().contains("legacy_field"));

        serde_json::from_value::<LlmGatewayPayload<Value>>(json!({
            "provider": {
                "provider": "openai",
                "base_url": "https://example.invalid/v1",
                "model": "test",
                "api_key": null,
                "timeout_secs": 30,
                "extra_body_json": null
            }
        }))
        .expect_err("gateway payload must require request");
    }

    #[test]
    fn stream_chunk_rejects_unknown_fields_and_roundtrips_tool_calls() {
        let error = serde_json::from_value::<LlmStreamChunk>(json!({
            "content": "tool",
            "reasoning_content": null,
            "tool_calls": null,
            "finish_reason": null,
            "index": 0,
            "usage": null,
            "legacy_field": true
        }))
        .expect_err("unknown stream chunk fields must fail at the sidecar boundary");
        assert!(error.to_string().contains("legacy_field"));

        let chunk = LlmStreamChunk {
            content: None,
            reasoning_content: Some("reasoning".to_string()),
            tool_calls: Some(vec![LlmStreamToolCall {
                id: "call-1".to_string(),
                name: "lookup".to_string(),
                arguments: json!({"key": "value"}),
                stream_index: Some(0),
                provider_metadata: Some(json!({"signature": "opaque"})),
            }]),
            finish_reason: Some("tool_calls".to_string()),
            index: 1,
            usage: None,
        };
        let encoded = serde_json::to_value(&chunk).expect("stream chunk should serialize");
        let decoded: LlmStreamChunk =
            serde_json::from_value(encoded).expect("stream chunk should deserialize");
        assert_eq!(decoded, chunk);
    }

    #[test]
    fn chat_request_rejects_unknown_fields_and_roundtrips_wire_options() {
        let error = serde_json::from_value::<LlmChatRequest>(json!({
            "messages": [],
            "temperature": null,
            "max_tokens": null,
            "tools": null,
            "tool_choice": null,
            "stop_sequences": null,
            "legacy_field": true
        }))
        .expect_err("unknown chat request fields must fail at the sidecar boundary");
        assert!(error.to_string().contains("legacy_field"));

        let request = LlmChatRequest {
            prompt_definition: None,
            protected_output_contract: None,
            messages: vec![LlmChatMessage {
                role: LlmMessageRole::Tool,
                content: "result".to_string(),
                tool_calls: None,
                tool_call_id: Some("call-1".to_string()),
            }],
            vision_images: Vec::new(),
            temperature: Some(0.2),
            max_tokens: Some(256),
            response_format: Some(LlmResponseFormat::json_object()),
            stream_include_usage: true,
            cache_scope_key: Some("scope".to_string()),
            cache_breakpoints: vec![LlmPromptCacheBreakpoint {
                message_index: 0,
                byte_offset: 6,
            }],
            cache_mode: Some(LlmPromptCacheMode::Explicit),
            tools: Some(vec![json!({"type": "function"})]),
            tool_choice: Some("auto".to_string()),
            stop_sequences: Some(vec!["DONE".to_string()]),
        };
        let encoded = serde_json::to_value(&request).expect("chat request should serialize");
        let decoded: LlmChatRequest =
            serde_json::from_value(encoded).expect("chat request should deserialize");
        assert_eq!(decoded, request);
    }

    #[test]
    fn probe_output_rejects_unknown_fields() {
        let error = serde_json::from_value::<LlmProbeOutput>(json!({
            "response_preview": "pong",
            "usage": null,
            "finish_reason": "stop",
            "legacy_field": true
        }))
        .expect_err("unknown probe output fields must fail at the sidecar boundary");

        assert!(error.to_string().contains("legacy_field"));
    }

    #[test]
    fn probe_output_requires_nullable_fields_to_be_present() {
        for output in [
            json!({
                "response_preview": "pong",
                "finish_reason": "stop"
            }),
            json!({
                "response_preview": "pong",
                "usage": null
            }),
        ] {
            serde_json::from_value::<LlmProbeOutput>(output)
                .expect_err("probe output must keep its explicit nullable fields");
        }
    }

    #[test]
    fn probe_output_roundtrips_usage_without_provider_types() {
        let output = LlmProbeOutput {
            response_preview: "pong".to_string(),
            usage: Some(usage()),
            finish_reason: Some("stop".to_string()),
        };

        let encoded = serde_json::to_value(&output).expect("probe output should serialize");
        let decoded: LlmProbeOutput =
            serde_json::from_value(encoded).expect("probe output should deserialize");

        assert_eq!(decoded, output);
    }
}
