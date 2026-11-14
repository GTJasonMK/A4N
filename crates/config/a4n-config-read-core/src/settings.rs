//! System backup format. Personal connections and device paths stay out of exports.
use a4n_api_contract::config::{
    CreateEmbeddingInput, CreateLlmInput, ImageConfigInput, PromptRow, VideoConfigInput,
};
use a4n_db::config::{
    SettingsAllConfigImportCounts, SettingsAllConfigRows, SettingsAllImportTableCounts,
};
use a4n_domain::config::ModelConfigRecord;
use a4n_domain::provider_access::{ConfigScope, ModelConfigBinding, ModelModality, ModelProvider};
use a4n_error::AppError;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const SETTINGS_ALL_FORMAT_VERSION: &str = "4.0";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "modality",
    content = "parameters",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ModelDraft {
    Llm(CreateLlmInput),
    Image(ImageConfigInput),
    Video(VideoConfigInput),
    Embedding(CreateEmbeddingInput),
}

impl ModelDraft {
    pub fn model(&self) -> &str {
        match self {
            Self::Llm(input) => &input.model,
            Self::Image(input) => &input.model,
            Self::Video(input) => &input.model,
            Self::Embedding(input) => &input.model,
        }
    }
    pub fn kind(&self) -> ModelModality {
        match self {
            Self::Llm(_) => ModelModality::Llm,
            Self::Image(_) => ModelModality::Image,
            Self::Video(_) => ModelModality::Video,
            Self::Embedding(_) => ModelModality::Embedding,
        }
    }
    pub fn binding(&self) -> &ModelConfigBinding {
        match self {
            Self::Llm(input) => &input.binding,
            Self::Image(input) => &input.binding,
            Self::Video(input) => &input.binding,
            Self::Embedding(input) => &input.binding,
        }
    }
    pub fn binding_mut(&mut self) -> &mut ModelConfigBinding {
        match self {
            Self::Llm(input) => &mut input.binding,
            Self::Image(input) => &mut input.binding,
            Self::Video(input) => &mut input.binding,
            Self::Embedding(input) => &mut input.binding,
        }
    }
    pub fn name(&self) -> &str {
        match self {
            Self::Llm(input) => &input.name,
            Self::Image(input) => &input.name,
            Self::Video(input) => &input.name,
            Self::Embedding(input) => &input.name,
        }
    }
    pub fn from_record(record: ModelConfigRecord) -> Result<Self, AppError> {
        let binding = record.access().binding();
        Ok(match record {
            ModelConfigRecord::Llm(r) => Self::Llm(CreateLlmInput {
                binding,
                name: r.name,
                model: r.model,
                max_concurrent: r.max_concurrent,
                timeout_secs: r.timeout_secs,
                max_context_tokens: r.max_context_tokens,
                max_output_tokens: r.max_output_tokens,
                agent_protocol: r.agent_protocol,
                extra_body_json: r.extra_body_json,
                pricing: super::pricing_from_json(&r.pricing_json)?,
            }),
            ModelConfigRecord::Image(r) => Self::Image(ImageConfigInput {
                binding,
                name: r.name,
                model: r.model,
                max_concurrent: r.max_concurrent,
                supported_sizes: a4n_config::image_sizes_from_json(&r.supported_sizes_json)?,
                pricing: super::pricing_from_json(&r.pricing_json)?,
            }),
            ModelConfigRecord::Video(r) => Self::Video(VideoConfigInput {
                binding,
                name: r.name,
                model: r.model,
                max_concurrent: r.max_concurrent,
                default_width: r.default_width,
                default_height: r.default_height,
                default_duration_secs: r.default_duration_secs,
                min_duration_secs: r.min_duration_secs,
                max_duration_secs: r.max_duration_secs,
                duration_mode: r
                    .duration_mode
                    .parse::<a4n_domain::VideoDurationMode>()
                    .map_err(|error| AppError::ConfigError(error.to_string()))?,
                supported_durations_json: r.supported_durations_json,
                default_fps: r.default_fps,
                pricing: super::pricing_from_json(&r.pricing_json)?,
            }),
            ModelConfigRecord::Embedding(r) => Self::Embedding(CreateEmbeddingInput {
                binding,
                name: r.name,
                model: r.model,
                dimension: r.dimension,
                batch_size: r.batch_size,
                pricing: super::pricing_from_json(&r.pricing_json)?,
            }),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemModelBackup {
    pub config: ModelDraft,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemConnectionBackup {
    pub id: i64,
    pub version: i64,
    pub provider_id: String,
    pub name: String,
    pub base_url: String,
    pub credential_ciphertext: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllConfigsExport {
    pub version: String,
    pub export_time: String,
    pub providers: Vec<ModelProvider>,
    pub connections: Vec<SystemConnectionBackup>,
    pub models: Vec<SystemModelBackup>,
    pub prompts_modified: Vec<PromptRow>,
    pub settings: SettingsAllConfigRows,
}

pub fn validate_all_configs_export(incoming: &AllConfigsExport) -> Result<(), String> {
    if incoming.version != SETTINGS_ALL_FORMAT_VERSION {
        return Err(format!("配置备份版本必须为 {SETTINGS_ALL_FORMAT_VERSION}"));
    }
    let mut providers = HashMap::new();
    for provider in &incoming.providers {
        super::provider_access::validate_provider_capabilities(provider)
            .map_err(|error| error.to_string())?;
        if providers.insert(&provider.id, provider).is_some() {
            return Err("备份包含重复厂家".into());
        }
    }
    let mut connections = HashMap::new();
    let mut connection_names = HashSet::new();
    for connection in &incoming.connections {
        if connection.id <= 0
            || connection.version <= 0
            || connection.name.trim().is_empty()
            || connection.name.len() > 256
            || connections.insert(connection.id, connection).is_some()
            || !connection_names.insert((&connection.provider_id, &connection.name))
        {
            return Err("备份连接身份或名称无效、重复".into());
        }
        if !providers.contains_key(&connection.provider_id) {
            return Err("备份连接引用了缺失厂家".into());
        }
        a4n_domain::provider_access::validate_connection_url(&connection.base_url)?;
    }
    let mut names = HashSet::new();
    let mut defaults = HashSet::new();
    for model in &incoming.models {
        let binding = model.config.binding();
        let kind = model.config.kind();
        if !a4n_domain::provider_access::is_model_manufacturer(&binding.provider_id)
            && !(kind == ModelModality::Embedding && binding.provider_id == "local-hash")
        {
            return Err("备份仍包含按中转平台归类的模型，请先按真实厂家迁移或重新导出".into());
        }
        if !names.insert((kind, model.config.name().trim())) {
            return Err("备份包含重复模型名称".into());
        }
        if model.is_default && !defaults.insert(kind) {
            return Err("同一模态只能有一个系统默认模型".into());
        }
        if binding.scope != ConfigScope::System {
            return Err("系统备份不能包含个人模型".into());
        }
        let provider = providers
            .get(&binding.provider_id)
            .ok_or("备份模型引用了缺失厂家")?;
        let service = provider.service(&binding.service_id)?;
        if service.adapter.modality() != kind {
            return Err("备份模型与接入服务模态不一致".into());
        }
        match binding.connection_id {
            Some(id) if service.adapter.requires_connection() => {
                if connections
                    .get(&id)
                    .ok_or("备份模型引用了缺失连接")?
                    .provider_id
                    != binding.provider_id
                {
                    return Err("备份连接与模型厂家不一致".into());
                }
            }
            None if !service.adapter.requires_connection() => {}
            _ => return Err("备份模型连接无效".into()),
        }
    }
    let mut prompts = HashSet::new();
    for row in &incoming.prompts_modified {
        if row.name.trim().is_empty()
            || row.content.trim().is_empty()
            || !prompts.insert(row.name.trim())
        {
            return Err("提示词名称或内容为空、重复".into());
        }
    }
    let mut themes = HashSet::new();
    let mut active = HashSet::new();
    let mut theme_defaults = HashSet::new();
    for row in &incoming.settings.themes {
        if row.name.trim().is_empty()
            || !themes.insert((row.user_id, row.name.trim()))
            || row.is_active && !active.insert(row.user_id)
            || row.is_system_default && !theme_defaults.insert(row.mode.to_string())
        {
            return Err("主题名称、激活项或默认项无效、重复".into());
        }
    }
    let mut keys = HashSet::new();
    for row in &incoming.settings.system_settings {
        if row.key.trim().is_empty()
            || row.category.trim().is_empty()
            || !keys.insert(row.key.trim())
        {
            return Err("系统设置 key 或 category 为空、重复".into());
        }
    }
    Ok(())
}

pub fn import_details_from_counts(
    counts: SettingsAllConfigImportCounts,
    prompt_imported: usize,
) -> Vec<String> {
    let detail = |label: &str, c: SettingsAllImportTableCounts| {
        format!("{label}：导入 {}，跳过 {}", c.imported, c.skipped)
    };
    vec![
        detail("主题", counts.theme),
        detail("系统设置", counts.system_settings),
        format!("提示词：导入 {prompt_imported}"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backup_rejects_old_format_personal_and_gateway_bindings() {
        let mut backup = AllConfigsExport {
            version: "3.0".into(),
            export_time: String::new(),
            providers: vec![],
            connections: vec![],
            models: vec![],
            prompts_modified: vec![],
            settings: SettingsAllConfigRows {
                themes: vec![],
                system_settings: vec![],
            },
        };
        assert!(validate_all_configs_export(&backup).is_err());
        backup.version = SETTINGS_ALL_FORMAT_VERSION.into();
        assert!(validate_all_configs_export(&backup).is_ok());
        backup.providers = a4n_domain::provider_access::bootstrap_providers();
        backup.models.push(SystemModelBackup {
            is_default: true,
            config: ModelDraft::Embedding(CreateEmbeddingInput {
                binding: ModelConfigBinding {
                    provider_id: "local-hash".into(),
                    service_id: "embedding".into(),
                    connection_id: None,
                    scope: ConfigScope::Personal,
                },
                name: "private".into(),
                model: "local-hash".into(),
                dimension: 384,
                batch_size: 16,
                pricing: Default::default(),
            }),
        });
        assert!(
            validate_all_configs_export(&backup)
                .unwrap_err()
                .contains("个人模型")
        );
        backup.models[0].config.binding_mut().scope = ConfigScope::System;
        assert!(validate_all_configs_export(&backup).is_ok());
        backup.models[0].config.binding_mut().provider_id = "custom".into();
        assert!(
            validate_all_configs_export(&backup)
                .unwrap_err()
                .contains("按中转平台归类")
        );
    }
}
