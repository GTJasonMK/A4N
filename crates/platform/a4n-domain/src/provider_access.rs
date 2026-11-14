use std::collections::HashSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mod manufacturers;
mod model_catalog;
mod presets;
pub use manufacturers::{is_model_manufacturer, manufacturer_for_model, service_for_adapter};
pub use presets::{ProviderModelPreset, ProviderModelPresetParameters};

pub use a4n_provider_access_contract::{
    ModelAdapter, ModelAdapterDescriptor, ModelModality, ProviderExecutionIdentity, ServiceLimits,
    TextAdapterOptions,
};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProviderService {
    pub id: String,
    pub name: String,
    pub adapter: ModelAdapter,
    pub enabled: bool,
    pub api_key_required: bool,
    pub default_base_url: Option<String>,
    pub trusted_internal_origin: bool,
    pub limits: ServiceLimits,
    pub text_options: TextAdapterOptions,
    #[serde(default)]
    pub model_presets: Vec<ProviderModelPreset>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ModelProvider {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub revision: i64,
    pub services: Vec<ProviderService>,
}

impl ModelProvider {
    pub fn validate(&self) -> Result<(), String> {
        validate_identifier(&self.id, "厂家 ID")?;
        if self.name.trim().is_empty() || self.name.len() > 256 {
            return Err("厂家名称必须为 1 至 256 个 UTF-8 字节".into());
        }
        if self.services.is_empty() || self.services.len() > 64 {
            return Err("厂家必须包含 1 至 64 个接入服务".into());
        }
        let mut ids = HashSet::new();
        for service in &self.services {
            validate_identifier(&service.id, "接入服务 ID")?;
            if !ids.insert(&service.id) {
                return Err(format!("接入服务 ID 重复：{}", service.id));
            }
            service.validate()?;
        }
        Ok(())
    }

    pub fn service(&self, id: &str) -> Result<&ProviderService, String> {
        self.services
            .iter()
            .find(|service| service.id == id)
            .ok_or_else(|| format!("厂家 {} 没有接入服务 {id}", self.id))
    }
}

impl ProviderService {
    pub fn validate(&self) -> Result<(), String> {
        let mut models = HashSet::new();
        if self.model_presets.len() > 256 {
            return Err("每个接入服务最多允许 256 个模型预设".into());
        }
        for preset in &self.model_presets {
            preset.validate(self.adapter.modality())?;
            for model in std::iter::once(&preset.model).chain(&preset.aliases) {
                if !models.insert(model) {
                    return Err(format!("模型预设重复：{model}"));
                }
            }
        }
        if self.name.trim().is_empty() || self.name.len() > 256 {
            return Err("接入服务名称必须为 1 至 256 个 UTF-8 字节".into());
        }
        if let Some(url) = &self.default_base_url {
            validate_connection_url(url)?;
        }
        if !self.adapter.requires_connection()
            && (self.default_base_url.is_some() || self.trusted_internal_origin)
        {
            return Err("本地算法不接受远程 API 地址".into());
        }
        if self.adapter.requires_api_key() && !self.api_key_required {
            return Err("该适配器要求 API Key，接入服务不能关闭认证要求".into());
        }
        if !self.adapter.requires_connection() && self.api_key_required {
            return Err("本地算法不接受 API Key".into());
        }
        if self.trusted_internal_origin && self.default_base_url.is_none() {
            return Err("受信任内网服务必须配置明确的默认地址".into());
        }
        if self.adapter.modality() != ModelModality::Llm
            && self.text_options != TextAdapterOptions::default()
        {
            return Err("文本适配参数只能用于文本服务".into());
        }
        if self.text_options.reasoning_replay && self.adapter != ModelAdapter::LlmChatCompletions {
            return Err("推理字段回放只适用于 Chat Completions 适配器".into());
        }
        if self.limits.max_duration_secs == Some(0) {
            return Err("视频时长上限必须大于零".into());
        }
        if self.adapter.modality() != ModelModality::Video
            && (self.limits.max_duration_secs.is_some() || self.limits.last_frame.is_some())
        {
            return Err("时长和尾帧限制只能用于视频服务".into());
        }
        if self.adapter.modality() == ModelModality::Embedding
            && self.limits != ServiceLimits::default()
        {
            return Err("Embedding 服务不接受生成能力限制".into());
        }
        if self.adapter.modality() != ModelModality::Llm
            && (self.limits.tools.is_some() || self.limits.vision.is_some())
        {
            return Err("工具和视觉能力选项只能用于文本服务".into());
        }
        if self.text_options.prompt_cache_options
            && !matches!(
                self.adapter,
                ModelAdapter::LlmChatCompletions | ModelAdapter::LlmResponses
            )
        {
            return Err("该适配器不接受 OpenAI 提示缓存选项".into());
        }
        Ok(())
    }
}

pub fn validate_identifier(value: &str, label: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > 80
        || !value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
        })
    {
        return Err(format!(
            "{label} 必须为 1 至 80 个小写字母、数字、连字符或下划线"
        ));
    }
    Ok(())
}

pub fn validate_connection_url(value: &str) -> Result<String, String> {
    let value = crate::config::validate_http_base_url(value, "模型连接", None)?;
    let parsed = url::Url::parse(&value).map_err(|_| "模型连接地址无效".to_string())?;
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err("模型连接地址不能包含账号、密码、查询参数或片段".into());
    }
    Ok(value.trim_end_matches('/').to_string())
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConfigScope {
    #[default]
    Personal,
    System,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProviderConnectionSummary {
    pub id: i64,
    pub provider_id: String,
    pub name: String,
    pub scope: ConfigScope,
    pub base_url: String,
    pub has_api_key: bool,
    pub revision: i64,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CreateProviderConnection {
    pub provider_id: String,
    pub name: String,
    pub base_url: String,
    pub api_key: Option<String>,
    pub scope: ConfigScope,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum CredentialChange {
    Keep {},
    Replace { api_key: String },
    Clear {},
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct UpdateProviderConnection {
    pub connection_id: i64,
    pub scope: ConfigScope,
    pub name: String,
    pub base_url: String,
    pub credential: CredentialChange,
    pub expected_revision: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DeleteProviderConnection {
    pub connection_id: i64,
    pub scope: ConfigScope,
    pub expected_revision: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DeleteModelProvider {
    pub id: String,
    pub expected_revision: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ModelConfigBinding {
    pub provider_id: String,
    pub service_id: String,
    pub connection_id: Option<i64>,
    pub scope: ConfigScope,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRecordAccess {
    pub owner_user_id: Option<i64>,
    pub provider_id: String,
    pub service_id: String,
    pub connection_id: Option<i64>,
    pub revision: i64,
}

impl ModelRecordAccess {
    pub fn from_storage(
        owner_user_id: Option<i64>,
        provider_id: Option<&str>,
        service_id: Option<&str>,
        connection_id: Option<i64>,
        revision: i64,
    ) -> Result<Self, String> {
        let provider_id =
            provider_id.ok_or_else(|| "模型配置缺少厂家身份，请完成迁移".to_string())?;
        let service_id =
            service_id.ok_or_else(|| "模型配置缺少接入服务身份，请完成迁移".to_string())?;
        validate_identifier(provider_id, "厂家 ID")?;
        validate_identifier(service_id, "接入服务 ID")?;
        if owner_user_id.is_some_and(|id| id <= 0)
            || connection_id.is_some_and(|id| id <= 0)
            || revision <= 0
        {
            return Err("模型配置归属、连接或版本无效".into());
        }
        Ok(Self {
            owner_user_id,
            provider_id: provider_id.into(),
            service_id: service_id.into(),
            connection_id,
            revision,
        })
    }

    pub fn binding(&self) -> ModelConfigBinding {
        ModelConfigBinding {
            provider_id: self.provider_id.clone(),
            service_id: self.service_id.clone(),
            connection_id: self.connection_id,
            scope: if self.owner_user_id.is_some() {
                ConfigScope::Personal
            } else {
                ConfigScope::System
            },
        }
    }
}

pub fn builtin_providers() -> Vec<ModelProvider> {
    bootstrap_providers()
        .into_iter()
        .filter(|provider| is_model_manufacturer(&provider.id))
        .collect()
}

/// Includes the definitions needed to read/import historical protocol bindings.
pub fn bootstrap_providers() -> Vec<ModelProvider> {
    let mut providers: Vec<ModelProvider> = Vec::new();
    for preset in crate::llm::LLM_PROVIDER_CAPABILITIES {
        let (provider_id, service_id) = legacy_provider_service(ModelModality::Llm, preset.id)
            .expect("built-in text preset mapping");
        let adapter = match preset.protocol {
            crate::llm::LlmProtocolKind::OpenAiChatCompletions => ModelAdapter::LlmChatCompletions,
            crate::llm::LlmProtocolKind::OpenAiResponses => ModelAdapter::LlmResponses,
            crate::llm::LlmProtocolKind::AnthropicMessages => ModelAdapter::LlmAnthropic,
            crate::llm::LlmProtocolKind::GeminiGenerateContent => ModelAdapter::LlmGemini,
        };
        let provider_name = match provider_id {
            "openai" => "OpenAI",
            "custom" => "自定义兼容接入",
            _ => preset.display_name,
        };
        let service = ProviderService {
            id: service_id.into(),
            name: preset.protocol.display_name().into(),
            adapter,
            enabled: true,
            api_key_required: provider_id != "custom" && provider_id != "ollama",
            default_base_url: (!preset.default_base_url.is_empty())
                .then(|| preset.default_base_url.into()),
            trusted_internal_origin: provider_id == "ollama",
            limits: ServiceLimits::default(),
            text_options: TextAdapterOptions {
                reasoning_replay: preset.id == "deepseek",
                prompt_cache_options: preset.supports_prompt_cache_options,
                native_json_schema: matches!(
                    preset.id,
                    "openai"
                        | "openai-responses"
                        | "custom-responses"
                        | "anthropic"
                        | "custom-anthropic"
                        | "gemini"
                        | "custom-gemini"
                ),
            },
            model_presets: Vec::new(),
        };
        add_service(&mut providers, provider_id, provider_name, service);
    }
    for (provider_id, name, adapter, service_id, url) in [
        (
            "openai",
            "OpenAI / ChatGPT",
            ModelAdapter::OpenaiCompatibleImageEdit,
            "image",
            Some("https://api.openai.com/v1"),
        ),
        (
            "doubao",
            "豆包 / 火山方舟",
            ModelAdapter::SeedreamImage,
            "image",
            Some("https://ark.cn-beijing.volces.com/api/v3"),
        ),
        (
            "doubao",
            "豆包 / 火山方舟",
            ModelAdapter::ArkVideo,
            "video",
            Some("https://ark.cn-beijing.volces.com/api/v3"),
        ),
        (
            "qwen",
            "通义千问 / 万相",
            ModelAdapter::DashscopeImage,
            "image",
            Some("https://dashscope.aliyuncs.com/api/v1"),
        ),
        (
            "qwen",
            "通义千问 / 万相",
            ModelAdapter::DashscopeVideo,
            "video",
            Some("https://dashscope.aliyuncs.com/api/v1"),
        ),
        (
            "google-vertex",
            "Google Vertex AI / Veo",
            ModelAdapter::VertexVeoVideo,
            "video",
            None,
        ),
        (
            "custom",
            "自定义兼容接入",
            ModelAdapter::OpenaiCompatibleImage,
            "image",
            None,
        ),
        (
            "custom",
            "自定义兼容接入",
            ModelAdapter::OpenaiCompatibleImageEdit,
            "image-edit",
            None,
        ),
        (
            "custom",
            "自定义兼容接入",
            ModelAdapter::OpenaiChatImage,
            "image-chat",
            None,
        ),
        (
            "cliproxy",
            "CLIProxy 兼容服务",
            ModelAdapter::CliproxyImage,
            "image",
            None,
        ),
        (
            "stable-diffusion",
            "Stable Diffusion WebUI",
            ModelAdapter::StableDiffusion,
            "image",
            Some("http://127.0.0.1:7860"),
        ),
        (
            "comfyui",
            "ComfyUI",
            ModelAdapter::Comfyui,
            "image",
            Some("http://127.0.0.1:8188"),
        ),
        (
            "custom",
            "自定义兼容接入",
            ModelAdapter::OpenaiCompatibleVideo,
            "video",
            None,
        ),
        (
            "custom",
            "自定义兼容接入",
            ModelAdapter::OpenaiChatVideo,
            "video-chat",
            None,
        ),
        (
            "newapi",
            "New API 兼容服务",
            ModelAdapter::NewapiVideo,
            "video",
            None,
        ),
        (
            "gemini",
            "Google Gemini",
            ModelAdapter::GeminiVeoVideo,
            "video",
            Some("https://generativelanguage.googleapis.com/v1beta"),
        ),
        (
            "seedance",
            "Seedance 兼容服务",
            ModelAdapter::Seedance2Video,
            "video",
            None,
        ),
        (
            "cliproxy",
            "CLIProxy 兼容服务",
            ModelAdapter::CliproxyOpenaiVideo,
            "video",
            None,
        ),
        (
            "custom",
            "自定义兼容接入",
            ModelAdapter::EmbeddingApi,
            "embedding",
            None,
        ),
        (
            "fastembed",
            "FastEmbed 本地模型",
            ModelAdapter::Fastembed,
            "embedding",
            None,
        ),
        (
            "local-hash",
            "本地哈希（开发）",
            ModelAdapter::LocalHash,
            "embedding",
            None,
        ),
    ] {
        add_service(
            &mut providers,
            provider_id,
            name,
            ProviderService {
                id: service_id.into(),
                name: service_id.into(),
                adapter,
                enabled: true,
                api_key_required: adapter.requires_api_key()
                    || adapter.modality() == ModelModality::Video,
                default_base_url: url.map(str::to_string),
                trusted_internal_origin: matches!(
                    adapter,
                    ModelAdapter::StableDiffusion | ModelAdapter::Comfyui
                ),
                limits: ServiceLimits::default(),
                text_options: TextAdapterOptions::default(),
                model_presets: Vec::new(),
            },
        );
    }
    manufacturers::organize(&mut providers);
    presets::configure_builtin_presets(&mut providers);
    providers
}

fn add_service(providers: &mut Vec<ModelProvider>, id: &str, name: &str, service: ProviderService) {
    if let Some(provider) = providers.iter_mut().find(|provider| provider.id == id) {
        provider.services.push(service);
    } else {
        providers.push(ModelProvider {
            id: id.into(),
            name: name.into(),
            enabled: true,
            revision: 1,
            services: vec![service],
        });
    }
}

pub fn legacy_provider_service(kind: ModelModality, backend: &str) -> Result<(&str, &str), String> {
    let mapping = match (kind, backend) {
        (ModelModality::Llm, "openai") => ("openai", "chat"),
        (ModelModality::Llm, "openai-responses") => ("openai", "responses"),
        (ModelModality::Llm, "custom-chat-completions") => ("custom", "chat"),
        (ModelModality::Llm, "custom-responses") => ("custom", "responses"),
        (ModelModality::Llm, "custom-anthropic") => ("custom", "anthropic"),
        (ModelModality::Llm, "custom-gemini") => ("custom", "gemini"),
        (ModelModality::Llm, "anthropic") => ("anthropic", "text"),
        (ModelModality::Llm, "gemini") => ("gemini", "text"),
        (
            ModelModality::Llm,
            "deepseek" | "grok" | "qwen" | "moonshot" | "zhipu" | "doubao" | "siliconflow"
            | "ollama",
        ) => (backend, "text"),
        (ModelModality::Image, "openai-compatible-image") => ("custom", "image"),
        (ModelModality::Image, "openai-compatible-image-edit") => ("custom", "image-edit"),
        (ModelModality::Image, "seedream-image") => ("doubao", "image"),
        (ModelModality::Image, "dashscope-image") => ("qwen", "image"),
        (ModelModality::Image, "openai-chat-image") => ("custom", "image-chat"),
        (ModelModality::Image, "cliproxy-image") => ("cliproxy", "image"),
        (ModelModality::Image, "stable-diffusion") => ("stable-diffusion", "image"),
        (ModelModality::Image, "comfyui") => ("comfyui", "image"),
        (ModelModality::Video, "openai-compatible-video") => ("custom", "video"),
        (ModelModality::Video, "openai-chat-video") => ("custom", "video-chat"),
        (ModelModality::Video, "newapi-video") => ("newapi", "video"),
        (ModelModality::Video, "gemini-veo-video") => ("gemini", "video"),
        (ModelModality::Video, "seedance2-video") => ("seedance", "video"),
        (ModelModality::Video, "ark-video") => ("doubao", "video"),
        (ModelModality::Video, "dashscope-video") => ("qwen", "video"),
        (ModelModality::Video, "vertex-veo-video") => ("google-vertex", "video"),
        (ModelModality::Video, "cliproxy-openai-video") => ("cliproxy", "video"),
        (ModelModality::Embedding, "api") => ("custom", "embedding"),
        (ModelModality::Embedding, "fastembed") => ("fastembed", "embedding"),
        (ModelModality::Embedding, "local_hash") => ("local-hash", "embedding"),
        _ => {
            return Err(format!(
                "无法迁移未识别的 {} 接入类型：{backend}",
                kind.as_str()
            ));
        }
    };
    Ok(mapping)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider() -> ModelProvider {
        ModelProvider {
            id: "example".into(),
            name: "示例厂家".into(),
            enabled: true,
            revision: 1,
            services: vec![ProviderService {
                id: "chat".into(),
                name: "文本".into(),
                adapter: ModelAdapter::LlmChatCompletions,
                enabled: true,
                default_base_url: Some("https://example.com/v1".into()),
                api_key_required: false,
                trusted_internal_origin: false,
                limits: ServiceLimits::default(),
                text_options: TextAdapterOptions::default(),
                model_presets: Vec::new(),
            }],
        }
    }

    #[test]
    fn a_new_provider_uses_a_declared_adapter_without_a_vendor_enum() {
        let mut provider = provider();
        provider.id = "new-vendor".into();
        assert!(provider.validate().is_ok());
        assert_eq!(
            provider.service("chat").unwrap().adapter.modality(),
            ModelModality::Llm
        );
        assert!(serde_json::from_str::<ModelAdapter>("\"unimplemented-protocol\"").is_err());
    }

    #[test]
    fn rejects_duplicate_services_and_invalid_modality_options() {
        let mut provider = provider();
        provider.services.push(provider.services[0].clone());
        assert!(provider.validate().unwrap_err().contains("重复"));
        provider.services.pop();
        provider.services[0].limits.max_duration_secs = Some(10);
        assert!(provider.validate().is_err());
    }

    #[test]
    fn connection_urls_keep_path_prefixes_and_reject_embedded_secrets() {
        assert_eq!(
            validate_connection_url(" https://example.com/prefix/v1/ ").unwrap(),
            "https://example.com/prefix/v1"
        );
        for url in [
            "https://user:password@example.com/v1",
            "https://example.com/v1?key=secret",
            "https://example.com/v1#secret",
            "file:///tmp/model",
        ] {
            assert!(validate_connection_url(url).is_err());
        }
    }

    #[test]
    fn builtins_are_valid_and_legacy_protocols_have_exact_mappings() {
        let providers = bootstrap_providers();
        let mut ids = HashSet::new();
        let mut adapters = HashSet::new();
        for provider in &providers {
            assert!(ids.insert(&provider.id));
            provider.validate().unwrap();
            adapters.extend(provider.services.iter().map(|service| service.adapter));
        }
        assert_eq!(adapters.len(), ModelAdapter::ALL.len());
        for preset in crate::llm::LLM_PROVIDER_CAPABILITIES {
            let (provider, service) =
                legacy_provider_service(ModelModality::Llm, preset.id).unwrap();
            assert!(
                providers
                    .iter()
                    .find(|item| item.id == provider)
                    .unwrap()
                    .service(service)
                    .is_ok()
            );
        }
        assert!(legacy_provider_service(ModelModality::Video, "unknown").is_err());
    }
}
