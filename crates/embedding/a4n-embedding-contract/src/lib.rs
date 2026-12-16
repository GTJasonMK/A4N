//! Serialized contracts for the embedding sidecar.
//!
//! Provider implementations, model storage, and sidecar transport stay
//! outside this crate so clients can depend on the wire types alone.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use a4n_embedding_value_contract::EmbeddingModelIdentity;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EmbedTextsPayload {
    pub identity: a4n_provider_access_contract::ProviderExecutionIdentity,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    pub model: String,
    pub dimension: usize,
    pub batch_size: usize,
    pub texts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EmbedTextsOutput {
    pub identity: EmbeddingModelIdentity,
    pub embeddings: Vec<Vec<f32>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EmbeddingModelPayload {
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LocalEmbeddingModelSummary {
    pub name: String,
    pub model_code: String,
    pub description: String,
    pub dimension: usize,
    pub downloaded: bool,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EmbeddingModelDownloadInfoSummary {
    pub model_name: String,
    pub model_code: String,
    pub total_size_bytes: u64,
    pub downloaded_size_bytes: u64,
    pub missing_size_bytes: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedding_contract_rejects_unknown_fields() {
        let error = serde_json::from_value::<EmbedTextsPayload>(serde_json::json!({
            "identity": {
                "provider_id": "local",
                "service_id": "local-hash",
                "provider_revision": 1,
                "adapter": "local-hash",
                "api_key_required": false,
                "limits": {},
                "text_options": {
                    "reasoning_replay": false,
                    "prompt_cache_options": false,
                    "native_json_schema": false
                }
            },
            "base_url": null,
            "api_key": null,
            "model": "local-sha256-hash",
            "dimension": 384,
            "batch_size": 8,
            "texts": [],
            "legacy_field": true
        }))
        .expect_err("unknown embedding payload fields must fail");
        assert!(error.to_string().contains("legacy_field"));
    }

    #[test]
    fn embedding_output_rejects_unknown_fields() {
        let error = serde_json::from_value::<EmbedTextsOutput>(serde_json::json!({
            "identity": {"backend": "LocalHash", "model": "local", "dimension": 2},
            "embeddings": [[0.0, 1.0]],
            "legacy_field": true
        }))
        .expect_err("unknown embedding output fields must fail");
        assert!(error.to_string().contains("legacy_field"));
    }
}
