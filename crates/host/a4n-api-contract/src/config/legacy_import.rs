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

impl LegacyModelImportReceipt {
    pub fn verify_input(&self, input: &LegacyModelImportInput) -> Result<(), String> {
        use std::collections::HashSet;
        let fingerprint = a4n_domain::generation::canonical_json_sha256(input)
            .map_err(|error| error.to_string())?;
        let mut sources: HashSet<_> = input
            .models
            .iter()
            .map(|model| (model.modality.as_str(), model.local_id))
            .collect();
        let mut targets = HashSet::new();
        if self.source_id != input.source_id
            || self.fingerprint != fingerprint
            || self.models.len() != input.models.len()
            || sources.len() != input.models.len()
            || self.models.iter().any(|model| {
                model.config_id <= 0
                    || model.connection_id.is_some_and(|id| id <= 0)
                    || !sources.remove(&(model.modality.as_str(), model.local_id))
                    || !targets.insert((model.modality.as_str(), model.config_id))
            })
        {
            return Err("模型迁移回执与原配置不一致".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipt_requires_the_source_fingerprint_and_a_bijective_positive_id_mapping() {
        let input = LegacyModelImportInput {
            source_id: "source".into(),
            defaults: vec![],
            system_keys: vec![],
            models: [1, 2]
                .map(|local_id| LegacyModelInput {
                    local_id,
                    modality: ModelModality::Llm,
                    backend: "openai".into(),
                    base_url: Some("https://example.test/v1".into()),
                    api_key: Some("preserved-key".into()),
                    parameters: serde_json::json!({"model": "text"}),
                })
                .into(),
        };
        let receipt = LegacyModelImportReceipt {
            source_id: input.source_id.clone(),
            fingerprint: a4n_domain::generation::canonical_json_sha256(&input).unwrap(),
            models: [1, 2]
                .map(|id| ImportedModelId {
                    modality: ModelModality::Llm,
                    local_id: id,
                    config_id: 100 + id,
                    connection_id: Some(1),
                })
                .into(),
        };
        receipt.verify_input(&input).unwrap();
        for field in [
            "source",
            "fingerprint",
            "config",
            "connection",
            "source_mapping",
            "target_mapping",
            "count",
        ] {
            let mut invalid = receipt.clone();
            match field {
                "source" => invalid.source_id = "other".into(),
                "fingerprint" => invalid.fingerprint = "f".repeat(64),
                "config" => invalid.models[0].config_id = 0,
                "connection" => invalid.models[0].connection_id = Some(0),
                "source_mapping" => invalid.models[1].local_id = invalid.models[0].local_id,
                "target_mapping" => invalid.models[1].config_id = invalid.models[0].config_id,
                "count" => {
                    invalid.models.pop();
                }
                _ => unreachable!(),
            }
            assert!(invalid.verify_input(&input).is_err(), "{field}");
        }
    }
}
