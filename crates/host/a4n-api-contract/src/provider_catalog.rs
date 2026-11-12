pub use a4n_domain::provider_access::{
    ConfigScope, CreateProviderConnection, CredentialChange, DeleteModelProvider,
    DeleteProviderConnection, ModelAdapter, ModelAdapterDescriptor, ModelConfigBinding,
    ModelModality, ModelProvider, ProviderConnectionSummary, ProviderExecutionIdentity,
    ProviderModelPreset, ProviderModelPresetParameters, ProviderService, ServiceLimits,
    TextAdapterOptions, UpdateProviderConnection,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LlmProviderDescriptor {
    pub id: String,
    pub display_name: String,
    pub default_base_url: String,
    pub protocol: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ImageProviderDescriptor {
    pub id: String,
    pub display_name: String,
    pub requires_api_key: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct VideoProviderDescriptor {
    pub id: String,
    pub display_name: String,
    pub min_duration_secs: u32,
    pub max_duration_secs: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EmbeddingProviderDescriptor {
    pub id: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ModelProviderCatalog {
    pub providers: Vec<ModelProvider>,
    pub adapters: Vec<ModelAdapterDescriptor>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ListProviderConnectionsInput {
    pub scope: ConfigScope,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SelectSystemModelInput {
    pub modality: ModelModality,
    pub connection_id: i64,
}
