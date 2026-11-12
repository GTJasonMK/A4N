use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use a4n_domain::agent::{
    AGENT_PROTOCOL_JSON_COMPAT, AGENT_PROTOCOL_NATIVE_TOOL_CALLING, valid_agent_protocol,
};

pub use a4n_domain::cost::PricingPlan;
use a4n_provider_contract::{EmbeddingProviderConfig, LlmProviderConfig};

use crate::provider_catalog::ModelConfigBinding;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct UpdateModelInput<T> {
    pub expected_revision: i64,
    pub config: T,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BootstrapModelInput<T> {
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub config: T,
}

pub use a4n_domain::{ImageSize, VideoDurationMode};
pub use a4n_model_discovery_contract::{DiscoveredModel, ModelDiscoveryResult};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptRow {
    pub name: String,
    pub content: String,
}

/// Host adapter for settings import/export prompt side effects.
#[async_trait::async_trait]
pub trait SettingsAllHostPort: Send + Sync {
    async fn modified_prompts(&self) -> Result<Vec<PromptRow>, a4n_error::AppError>;

    async fn prepare_prompt_import(
        &self,
        rows: &[PromptRow],
    ) -> Result<Vec<(String, String)>, a4n_error::AppError>;

    async fn import_prompts(
        &self,
        rows: Vec<PromptRow>,
        overwrite: bool,
    ) -> Result<Vec<String>, a4n_error::AppError>;

    async fn rollback_prompts(
        &self,
        snapshots: Vec<(String, String)>,
    ) -> Result<(), a4n_error::AppError>;
}

/// Host-facing settings export boundary.
#[async_trait::async_trait]
pub trait SettingsExportApplicationPort: Send + Sync {
    async fn export_all_configs_to_json(
        &self,
        caller_user_id: i64,
        host: &dyn SettingsAllHostPort,
    ) -> Result<String, a4n_error::AppError>;
}

/// Host-facing settings import boundary.
#[async_trait::async_trait]
pub trait SettingsImportApplicationPort: Send + Sync {
    async fn import_all_configs(
        &self,
        caller_user_id: i64,
        host: &dyn SettingsAllHostPort,
        input: ImportAllConfigsInput,
    ) -> Result<Vec<String>, a4n_error::AppError>;
}

/// AI provider configuration read boundary.
///
/// Persistence, validation, admin authorization and API projection stay in
/// the configuration owner. Hosts only route typed requests through this
/// port and never handle configuration ORM models.
#[async_trait::async_trait]
pub trait ConfigReadApplicationPort: Send + Sync {
    async fn provider_catalog(
        &self,
        caller_user_id: i64,
    ) -> Result<crate::provider_catalog::ModelProviderCatalog, a4n_error::AppError>;

    async fn provider_connections(
        &self,
        caller_user_id: i64,
        scope: crate::provider_catalog::ConfigScope,
    ) -> Result<Vec<crate::provider_catalog::ProviderConnectionSummary>, a4n_error::AppError>;

    async fn llm_configs_exist(&self) -> Result<bool, a4n_error::AppError>;

    async fn image_configs_exist(&self) -> Result<bool, a4n_error::AppError>;

    async fn video_configs_exist(&self) -> Result<bool, a4n_error::AppError>;

    async fn discovery_connection(
        &self,
        caller_user_id: i64,
        input: ModelDiscoveryInput,
    ) -> Result<a4n_provider_contract::ProviderConnectionConfig, a4n_error::AppError>;

    async fn llm_config_for_connectivity_test(
        &self,
        caller_user_id: i64,
        config_id: i64,
        scope: crate::provider_catalog::ConfigScope,
    ) -> Result<LlmProviderConfig, a4n_error::AppError>;

    async fn embedding_config_for_connectivity_test(
        &self,
        caller_user_id: i64,
        config_id: i64,
        scope: crate::provider_catalog::ConfigScope,
    ) -> Result<EmbeddingProviderConfig, a4n_error::AppError>;

    async fn image_config_for_connectivity_test(
        &self,
        caller_user_id: i64,
        config_id: i64,
        scope: crate::provider_catalog::ConfigScope,
    ) -> Result<ImageConfigForConnectivityTest, a4n_error::AppError>;

    async fn list_llm(
        &self,
        caller_user_id: i64,
        scope: crate::provider_catalog::ConfigScope,
    ) -> Result<Vec<LlmConfigSummary>, a4n_error::AppError>;

    async fn list_image(
        &self,
        caller_user_id: i64,
        scope: crate::provider_catalog::ConfigScope,
    ) -> Result<Vec<ImageConfigSummary>, a4n_error::AppError>;

    async fn list_video(
        &self,
        caller_user_id: i64,
        scope: crate::provider_catalog::ConfigScope,
    ) -> Result<Vec<VideoConfigSummary>, a4n_error::AppError>;

    async fn list_embedding(
        &self,
        caller_user_id: i64,
        scope: crate::provider_catalog::ConfigScope,
    ) -> Result<Vec<EmbeddingConfigSummary>, a4n_error::AppError>;
}

/// AI provider configuration mutation boundary.
///
/// Persistence, validation, admin authorization and API projection stay in
/// the configuration owner. Hosts only route typed requests through this
/// port and never handle configuration ORM models.
#[async_trait::async_trait]
pub trait ConfigMutationApplicationPort: Send + Sync {
    async fn import_legacy_models(
        &self,
        caller_user_id: i64,
        input: LegacyModelImportInput,
    ) -> Result<LegacyModelImportReceipt, a4n_error::AppError>;
    async fn select_system_model(
        &self,
        caller_user_id: i64,
        input: crate::provider_catalog::SelectSystemModelInput,
    ) -> Result<(), a4n_error::AppError>;
    async fn create_model_provider(
        &self,
        caller_user_id: i64,
        input: crate::provider_catalog::ModelProvider,
    ) -> Result<crate::provider_catalog::ModelProvider, a4n_error::AppError>;
    async fn update_model_provider(
        &self,
        caller_user_id: i64,
        input: crate::provider_catalog::ModelProvider,
    ) -> Result<crate::provider_catalog::ModelProvider, a4n_error::AppError>;
    async fn delete_model_provider(
        &self,
        caller_user_id: i64,
        input: crate::provider_catalog::DeleteModelProvider,
    ) -> Result<(), a4n_error::AppError>;
    async fn create_provider_connection(
        &self,
        caller_user_id: i64,
        input: crate::provider_catalog::CreateProviderConnection,
    ) -> Result<crate::provider_catalog::ProviderConnectionSummary, a4n_error::AppError>;
    async fn update_provider_connection(
        &self,
        caller_user_id: i64,
        input: crate::provider_catalog::UpdateProviderConnection,
    ) -> Result<crate::provider_catalog::ProviderConnectionSummary, a4n_error::AppError>;
    async fn delete_provider_connection(
        &self,
        caller_user_id: i64,
        input: crate::provider_catalog::DeleteProviderConnection,
    ) -> Result<(), a4n_error::AppError>;

    async fn insert_baseline_embedding_if_empty(&self) -> Result<bool, a4n_error::AppError>;

    async fn insert_baseline_llm_if_empty(
        &self,
        input: BootstrapModelInput<CreateLlmInput>,
    ) -> Result<bool, a4n_error::AppError>;

    async fn insert_baseline_image_if_empty(
        &self,
        input: BootstrapModelInput<ImageConfigInput>,
    ) -> Result<bool, a4n_error::AppError>;

    async fn insert_baseline_video_if_empty(
        &self,
        input: BootstrapModelInput<VideoConfigInput>,
    ) -> Result<bool, a4n_error::AppError>;

    async fn create_llm(
        &self,
        caller_user_id: i64,
        input: CreateLlmInput,
    ) -> Result<LlmConfigSummary, a4n_error::AppError>;

    async fn update_llm(
        &self,
        caller_user_id: i64,
        config_id: i64,
        input: UpdateLlmInput,
    ) -> Result<LlmConfigSummary, a4n_error::AppError>;

    async fn set_default_llm(
        &self,
        caller_user_id: i64,
        config_id: i64,
        scope: crate::provider_catalog::ConfigScope,
    ) -> Result<(), a4n_error::AppError>;

    async fn delete_llm(
        &self,
        caller_user_id: i64,
        config_id: i64,
        scope: crate::provider_catalog::ConfigScope,
    ) -> Result<(), a4n_error::AppError>;

    async fn create_image(
        &self,
        caller_user_id: i64,
        input: ImageConfigInput,
    ) -> Result<ImageConfigSummary, a4n_error::AppError>;

    async fn update_image(
        &self,
        caller_user_id: i64,
        config_id: i64,
        input: UpdateImageConfigInput,
    ) -> Result<ImageConfigSummary, a4n_error::AppError>;

    async fn set_default_image(
        &self,
        caller_user_id: i64,
        config_id: i64,
        scope: crate::provider_catalog::ConfigScope,
    ) -> Result<(), a4n_error::AppError>;

    async fn delete_image(
        &self,
        caller_user_id: i64,
        config_id: i64,
        scope: crate::provider_catalog::ConfigScope,
    ) -> Result<(), a4n_error::AppError>;

    async fn create_video(
        &self,
        caller_user_id: i64,
        input: VideoConfigInput,
    ) -> Result<VideoConfigSummary, a4n_error::AppError>;

    async fn update_video(
        &self,
        caller_user_id: i64,
        config_id: i64,
        input: UpdateVideoConfigInput,
    ) -> Result<VideoConfigSummary, a4n_error::AppError>;

    async fn set_default_video(
        &self,
        caller_user_id: i64,
        config_id: i64,
        scope: crate::provider_catalog::ConfigScope,
    ) -> Result<(), a4n_error::AppError>;

    async fn delete_video(
        &self,
        caller_user_id: i64,
        config_id: i64,
        scope: crate::provider_catalog::ConfigScope,
    ) -> Result<(), a4n_error::AppError>;

    async fn create_embedding(
        &self,
        caller_user_id: i64,
        input: CreateEmbeddingInput,
    ) -> Result<EmbeddingConfigSummary, a4n_error::AppError>;

    async fn update_embedding(
        &self,
        caller_user_id: i64,
        config_id: i64,
        input: UpdateEmbeddingInput,
    ) -> Result<EmbeddingConfigSummary, a4n_error::AppError>;

    async fn set_default_embedding(
        &self,
        caller_user_id: i64,
        config_id: i64,
        scope: crate::provider_catalog::ConfigScope,
    ) -> Result<(), a4n_error::AppError>;

    async fn delete_embedding(
        &self,
        caller_user_id: i64,
        config_id: i64,
        scope: crate::provider_catalog::ConfigScope,
    ) -> Result<(), a4n_error::AppError>;
}

/// Image configuration needed by the connectivity-test provider path.
///
/// This carries credentials inside the trusted worker boundary and must never
/// be returned by a public configuration API.
pub type ImageConfigForConnectivityTest = a4n_provider_contract::ImageProviderConfig;

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelDiscoveryInput {
    pub binding: ModelConfigBinding,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct EmbeddingConfigSummary {
    pub available: bool,
    pub effective_limits: crate::provider_catalog::ServiceLimits,
    pub binding: ModelConfigBinding,
    pub revision: i64,
    pub id: i64,
    pub name: String,
    pub backend: String,
    pub base_url: Option<String>,
    pub has_api_key: bool,
    pub model: String,
    pub dimension: i32,
    pub batch_size: i32,
    pub is_default: bool,
    pub pricing: PricingPlan,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CreateEmbeddingInput {
    pub name: String,
    pub binding: ModelConfigBinding,
    pub model: String,
    pub dimension: i32,
    pub batch_size: i32,
    #[serde(default)]
    pub pricing: PricingPlan,
}

pub type UpdateEmbeddingInput = UpdateModelInput<CreateEmbeddingInput>;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct ImageConfigSummary {
    pub available: bool,
    pub effective_limits: crate::provider_catalog::ServiceLimits,
    pub binding: ModelConfigBinding,
    pub revision: i64,
    pub id: i64,
    pub name: String,
    pub backend: String,
    pub base_url: String,
    pub has_api_key: bool,
    pub model: String,
    pub max_concurrent: i32,
    pub supported_sizes: Vec<ImageSize>,
    pub is_default: bool,
    pub pricing: PricingPlan,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ImageConfigInput {
    pub name: String,
    pub binding: ModelConfigBinding,
    pub model: String,
    pub max_concurrent: i32,
    pub supported_sizes: Vec<ImageSize>,
    #[serde(default)]
    pub pricing: PricingPlan,
}

pub type UpdateImageConfigInput = UpdateModelInput<ImageConfigInput>;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct LlmConfigSummary {
    pub available: bool,
    pub effective_limits: crate::provider_catalog::ServiceLimits,
    pub binding: ModelConfigBinding,
    pub revision: i64,
    pub id: i64,
    pub name: String,
    pub provider: String,
    pub base_url: String,
    pub has_api_key: bool,
    pub model: String,
    pub max_concurrent: i32,
    pub timeout_secs: i32,
    pub max_context_tokens: i32,
    pub max_output_tokens: i32,
    #[serde(default = "default_agent_protocol")]
    pub agent_protocol: String,
    pub extra_body_json: Option<Value>,
    pub is_default: bool,
    pub pricing: PricingPlan,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CreateLlmInput {
    pub name: String,
    pub binding: ModelConfigBinding,
    pub model: String,
    pub max_concurrent: i32,
    pub timeout_secs: i32,
    pub max_context_tokens: i32,
    pub max_output_tokens: i32,
    #[serde(default = "default_agent_protocol")]
    pub agent_protocol: String,
    pub extra_body_json: Option<Value>,
    #[serde(default)]
    pub pricing: PricingPlan,
}

pub type UpdateLlmInput = UpdateModelInput<CreateLlmInput>;

fn default_agent_protocol() -> String {
    AGENT_PROTOCOL_NATIVE_TOOL_CALLING.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct VideoConfigSummary {
    pub available: bool,
    pub effective_limits: crate::provider_catalog::ServiceLimits,
    pub binding: ModelConfigBinding,
    pub revision: i64,
    pub id: i64,
    pub name: String,
    pub backend: String,
    pub base_url: String,
    pub has_api_key: bool,
    pub model: String,
    pub max_concurrent: i32,
    pub default_width: i32,
    pub default_height: i32,
    pub default_duration_secs: i32,
    pub min_duration_secs: i32,
    pub max_duration_secs: i32,
    pub duration_mode: VideoDurationMode,
    pub supported_durations_json: Option<Value>,
    pub default_fps: i32,
    pub is_default: bool,
    pub pricing: PricingPlan,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct VideoConfigInput {
    pub name: String,
    pub binding: ModelConfigBinding,
    pub model: String,
    pub max_concurrent: i32,
    pub default_width: i32,
    pub default_height: i32,
    pub default_duration_secs: i32,
    pub min_duration_secs: i32,
    pub max_duration_secs: i32,
    pub duration_mode: VideoDurationMode,
    pub supported_durations_json: Option<Value>,
    pub default_fps: i32,
    #[serde(default)]
    pub pricing: PricingPlan,
}

pub type UpdateVideoConfigInput = UpdateModelInput<VideoConfigInput>;

pub fn optional_model_config_id_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({"anyOf": [{"type": "null"}, {"type": "integer", "const": -1}, {"type": "integer", "minimum": 1}]})
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ImportAllConfigsInput {
    pub settings_json: String,
    pub overwrite: bool,
}

mod legacy_import;
pub use legacy_import::*;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn binding() -> Value {
        json!({"provider_id":"example", "service_id":"service", "connection_id":7, "scope":"personal"})
    }

    fn rejects_inline_connection<T: serde::de::DeserializeOwned>(base: Value) {
        assert!(serde_json::from_value::<T>(base.clone()).is_ok());
        for field in [
            "base_url",
            "api_key_encrypted",
            "backend",
            "provider",
            "local_model_path",
        ] {
            let mut value = base.clone();
            value[field] = json!("forbidden-inline-value");
            assert!(serde_json::from_value::<T>(value).is_err(), "{field}");
        }
    }

    #[test]
    fn models_bind_connections_without_accepting_credentials_or_device_paths() {
        rejects_inline_connection::<CreateLlmInput>(
            json!({"binding":binding(), "name":"llm", "model":"model", "max_concurrent":1, "timeout_secs":30, "max_context_tokens":4096, "max_output_tokens":1024, "extra_body_json":null}),
        );
        rejects_inline_connection::<ImageConfigInput>(
            json!({"binding":binding(), "name":"image", "model":"model", "max_concurrent":1, "supported_sizes":[{"width":1024,"height":1024}]}),
        );
        rejects_inline_connection::<VideoConfigInput>(video());
        rejects_inline_connection::<CreateEmbeddingInput>(
            json!({"binding":binding(), "name":"embedding", "model":"model", "dimension":8, "batch_size":2}),
        );
    }

    #[test]
    fn model_updates_require_revision_and_complete_fields() {
        let value = json!({"expected_revision":3, "config":{"binding":binding(), "name":"llm", "model":"model", "max_concurrent":1, "timeout_secs":30, "max_context_tokens":4096, "max_output_tokens":1024, "extra_body_json":null}});
        let parsed: UpdateLlmInput = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(parsed.expected_revision, 3);
        assert_eq!(parsed.config.binding.connection_id, Some(7));
        let mut missing = value.clone();
        missing.as_object_mut().unwrap().remove("expected_revision");
        assert!(serde_json::from_value::<UpdateLlmInput>(missing).is_err());
        let mut missing = value;
        missing["config"].as_object_mut().unwrap().remove("name");
        assert!(serde_json::from_value::<UpdateLlmInput>(missing).is_err());
    }

    #[test]
    fn credential_actions_survive_transport_and_reject_ambiguous_key_updates() {
        use crate::provider_catalog::UpdateProviderConnection;
        for credential in [
            json!({"action":"keep"}),
            json!({"action":"clear"}),
            json!({"action":"replace","api_key":"synthetic-key"}),
        ] {
            let value = json!({"connection_id":7,"scope":"personal","name":"connection","base_url":"https://example.test/v1","expected_revision":3,"credential":credential});
            let parsed: UpdateProviderConnection = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(serde_json::to_value(parsed).unwrap(), value);
        }
        for credential in [
            json!({}),
            json!({"action":"replace"}),
            json!({"action":"keep","api_key":"unintended-key"}),
            json!({"action":"clear","api_key":"unintended-key"}),
        ] {
            assert!(serde_json::from_value::<UpdateProviderConnection>(json!({"connection_id":7,"scope":"personal","name":"connection","base_url":"https://example.test/v1","expected_revision":3,"credential":credential})).is_err());
        }
    }

    #[test]
    fn full_config_import_contract_is_strict() {
        assert!(
            serde_json::from_value::<ImportAllConfigsInput>(
                json!({"settings_json":"{}","overwrite":false})
            )
            .is_ok()
        );
        assert!(
            serde_json::from_value::<ImportAllConfigsInput>(
                json!({"settings_json":"{}","overwrite":false,"legacy_mode":true})
            )
            .is_err()
        );
    }

    #[test]
    fn discovery_requires_a_scoped_binding_and_rejects_inline_secrets() {
        let input: ModelDiscoveryInput =
            serde_json::from_value(json!({"binding":binding()})).unwrap();
        assert_eq!(input.binding.connection_id, Some(7));
        assert!(
            serde_json::from_value::<ModelDiscoveryInput>(
                json!({"binding":binding(),"api_key":"unintended-key"})
            )
            .is_err()
        );
        assert!(
            serde_json::from_value::<ModelDiscoveryInput>(
                json!({"provider":"openai","base_url":"https://example.test"})
            )
            .is_err()
        );
    }

    fn video() -> Value {
        json!({"binding":binding(),"name":"video","model":"model","max_concurrent":1,"default_width":1280,"default_height":720,"default_duration_secs":5,"min_duration_secs":1,"max_duration_secs":60,"duration_mode":"range","supported_durations_json":null,"default_fps":24})
    }

    #[test]
    fn video_duration_mode_wire_contract_is_strict() {
        let mut value = video();
        assert_eq!(
            serde_json::from_value::<VideoConfigInput>(value.clone())
                .unwrap()
                .duration_mode,
            VideoDurationMode::Range
        );
        value["duration_mode"] = json!(" fixed ");
        assert!(serde_json::from_value::<VideoConfigInput>(value).is_err());
    }
}
