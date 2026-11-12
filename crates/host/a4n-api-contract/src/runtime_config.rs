use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, de::Error};
use serde_json::Value;

pub const RUNTIME_CONFIG_SCHEMA_VERSION: u32 = 3;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RuntimeConfigSnapshot {
    #[serde(deserialize_with = "deserialize_runtime_schema_version")]
    #[schemars(extend("const" = RUNTIME_CONFIG_SCHEMA_VERSION))]
    pub schema_version: u32,
    #[serde(default)]
    pub web_search: Option<RuntimeWebSearchConfig>,
    #[serde(default)]
    pub web_fetch: Option<RuntimeWebFetchConfig>,
    #[serde(default)]
    pub client_context: Option<Value>,
}

impl RuntimeConfigSnapshot {
    pub fn without_secrets(&self) -> Self {
        let mut snapshot = self.clone();
        if let Some(config) = snapshot.web_search.as_mut() {
            config.api_key_encrypted = None;
        }
        snapshot
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RuntimeWebSearchConfig {
    pub protocol: String,
    pub provider: String,
    pub base_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_encrypted: Option<String>,
    pub model: String,
    pub max_results: u32,
    pub max_uses: u32,
    pub max_tokens: u32,
    pub timeout_secs: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RuntimeWebFetchConfig {
    pub enabled: bool,
    pub timeout_secs: u32,
    pub max_redirects: u32,
    pub max_response_bytes: u64,
    pub max_body_chars: u32,
    pub max_output_chars: u32,
}

fn deserialize_runtime_schema_version<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<u32, D::Error> {
    let version = u32::deserialize(deserializer)?;
    if version != RUNTIME_CONFIG_SCHEMA_VERSION {
        return Err(D::Error::custom(format!(
            "runtime_config_snapshot.schema_version 不支持: {version}；请升级客户端并迁移账号模型配置"
        )));
    }
    Ok(version)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn model_credentials_and_legacy_model_snapshots_are_rejected() {
        for key in [
            "llm",
            "llm_configs",
            "image",
            "video",
            "embedding",
            "system_llm_api_key_encrypted",
        ] {
            let mut input = json!({"schema_version": 3});
            input[key] = json!({"api_key_encrypted": "synthetic-key"});
            assert!(serde_json::from_value::<RuntimeConfigSnapshot>(input).is_err());
        }
        assert!(
            serde_json::from_value::<RuntimeConfigSnapshot>(json!({"schema_version": 2})).is_err()
        );
    }

    #[test]
    fn search_context_survives_redaction_without_carrying_its_secret() {
        let snapshot: RuntimeConfigSnapshot = serde_json::from_value(json!({
            "schema_version": 3,
            "web_search": {
                "protocol": "openai-chat", "provider": "example", "base_url": "https://example.test/v1",
                "api_key_encrypted": "search-test-key", "model": "search", "max_results": 5,
                "max_uses": 1, "max_tokens": 2048, "timeout_secs": 30
            },
            "client_context": {"frontend_kind": "tauri", "backend_kind": "remote_http"}
        })).unwrap();
        let sanitized = snapshot.without_secrets();
        assert!(
            sanitized
                .web_search
                .as_ref()
                .unwrap()
                .api_key_encrypted
                .is_none()
        );
        assert_eq!(sanitized.web_search.as_ref().unwrap().model, "search");
        assert_eq!(sanitized.client_context, snapshot.client_context);
        assert_eq!(
            snapshot.web_search.unwrap().api_key_encrypted.as_deref(),
            Some("search-test-key")
        );
    }
}
