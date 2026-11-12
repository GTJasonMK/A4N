use crate::provider_catalog::ModelModality;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LegacyModelImportInput {
    pub source_id: String,
    pub models: Vec<LegacyModelInput>,
    pub defaults: Vec<LegacyModelSelection>,
    pub system_keys: Vec<LegacySystemKey>,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LegacyModelInput {
    pub local_id: i64,
    pub modality: ModelModality,
    pub backend: String,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub parameters: Value,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LegacySystemKey {
    pub modality: ModelModality,
    pub api_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LegacyModelSelection {
    pub modality: ModelModality,
    pub local_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ImportedModelId {
    pub modality: ModelModality,
    pub local_id: i64,
    pub config_id: i64,
    pub connection_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LegacyModelImportReceipt {
    pub source_id: String,
    pub fingerprint: String,
    pub models: Vec<ImportedModelId>,
}
