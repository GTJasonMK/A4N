//! Provider execution metadata shared by Hosts and modality sidecars.
//! This crate contains no database, credential storage or transport implementation.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ModelModality {
    Llm,
    Image,
    Video,
    Embedding,
}

impl ModelModality {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Llm => "llm",
            Self::Image => "image",
            Self::Video => "video",
            Self::Embedding => "embedding",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum ModelAdapter {
    LlmChatCompletions,
    LlmResponses,
    LlmAnthropic,
    LlmGemini,
    OpenaiCompatibleImage,
    OpenaiCompatibleImageEdit,
    SeedreamImage,
    DashscopeImage,
    OpenaiChatImage,
    CliproxyImage,
    StableDiffusion,
    Comfyui,
    OpenaiCompatibleVideo,
    NewapiVideo,
    GeminiVeoVideo,
    Seedance2Video,
    ArkVideo,
    DashscopeVideo,
    VertexVeoVideo,
    CliproxyOpenaiVideo,
    OpenaiChatVideo,
    EmbeddingApi,
    Fastembed,
    LocalHash,
}

impl ModelAdapter {
    pub const ALL: &[Self] = &[
        Self::LlmChatCompletions,
        Self::LlmResponses,
        Self::LlmAnthropic,
        Self::LlmGemini,
        Self::OpenaiCompatibleImage,
        Self::OpenaiCompatibleImageEdit,
        Self::SeedreamImage,
        Self::DashscopeImage,
        Self::OpenaiChatImage,
        Self::CliproxyImage,
        Self::StableDiffusion,
        Self::Comfyui,
        Self::OpenaiCompatibleVideo,
        Self::NewapiVideo,
        Self::GeminiVeoVideo,
        Self::Seedance2Video,
        Self::ArkVideo,
        Self::DashscopeVideo,
        Self::VertexVeoVideo,
        Self::CliproxyOpenaiVideo,
        Self::OpenaiChatVideo,
        Self::EmbeddingApi,
        Self::Fastembed,
        Self::LocalHash,
    ];
    pub const fn modality(self) -> ModelModality {
        match self {
            Self::LlmChatCompletions
            | Self::LlmResponses
            | Self::LlmAnthropic
            | Self::LlmGemini => ModelModality::Llm,
            Self::OpenaiCompatibleImage
            | Self::OpenaiCompatibleImageEdit
            | Self::SeedreamImage
            | Self::DashscopeImage
            | Self::OpenaiChatImage
            | Self::CliproxyImage
            | Self::StableDiffusion
            | Self::Comfyui => ModelModality::Image,
            Self::OpenaiCompatibleVideo
            | Self::NewapiVideo
            | Self::GeminiVeoVideo
            | Self::Seedance2Video
            | Self::ArkVideo
            | Self::DashscopeVideo
            | Self::VertexVeoVideo
            | Self::CliproxyOpenaiVideo
            | Self::OpenaiChatVideo => ModelModality::Video,
            Self::EmbeddingApi | Self::Fastembed | Self::LocalHash => ModelModality::Embedding,
        }
    }
    pub const fn requires_connection(self) -> bool {
        !matches!(self, Self::Fastembed | Self::LocalHash)
    }
    pub const fn requires_api_key(self) -> bool {
        matches!(
            self,
            Self::OpenaiCompatibleImage
                | Self::OpenaiCompatibleImageEdit
                | Self::SeedreamImage
                | Self::DashscopeImage
                | Self::ArkVideo
                | Self::DashscopeVideo
                | Self::VertexVeoVideo
                | Self::OpenaiChatImage
                | Self::CliproxyImage
        )
    }
    pub const fn backend_id(self) -> &'static str {
        match self {
            Self::LlmChatCompletions => "custom-chat-completions",
            Self::LlmResponses => "custom-responses",
            Self::LlmAnthropic => "custom-anthropic",
            Self::LlmGemini => "custom-gemini",
            Self::OpenaiCompatibleImage => "openai-compatible-image",
            Self::OpenaiCompatibleImageEdit => "openai-compatible-image-edit",
            Self::SeedreamImage => "seedream-image",
            Self::DashscopeImage => "dashscope-image",
            Self::OpenaiChatImage => "openai-chat-image",
            Self::CliproxyImage => "cliproxy-image",
            Self::StableDiffusion => "stable-diffusion",
            Self::Comfyui => "comfyui",
            Self::OpenaiCompatibleVideo => "openai-compatible-video",
            Self::NewapiVideo => "newapi-video",
            Self::GeminiVeoVideo => "gemini-veo-video",
            Self::Seedance2Video => "seedance2-video",
            Self::ArkVideo => "ark-video",
            Self::DashscopeVideo => "dashscope-video",
            Self::VertexVeoVideo => "vertex-veo-video",
            Self::CliproxyOpenaiVideo => "cliproxy-openai-video",
            Self::OpenaiChatVideo => "openai-chat-video",
            Self::EmbeddingApi => "api",
            Self::Fastembed => "fastembed",
            Self::LocalHash => "local_hash",
        }
    }
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::LlmChatCompletions => "Chat Completions",
            Self::LlmResponses => "Responses",
            Self::LlmAnthropic => "Anthropic Messages",
            Self::LlmGemini => "Gemini GenerateContent",
            Self::OpenaiCompatibleImage => "Images Generations",
            Self::OpenaiCompatibleImageEdit => "Images Edits",
            Self::SeedreamImage => "Seedream / Ark Images",
            Self::DashscopeImage => "Qwen Image / DashScope",
            Self::OpenaiChatImage => "Chat Completions Image",
            Self::CliproxyImage => "Images JSON / xAI",
            Self::StableDiffusion => "Stable Diffusion WebUI",
            Self::Comfyui => "ComfyUI",
            Self::OpenaiCompatibleVideo => "Generic Video Jobs",
            Self::NewapiVideo => "Video Tasks (multipart)",
            Self::GeminiVeoVideo => "Gemini Veo",
            Self::Seedance2Video => "Seedance Video",
            Self::ArkVideo => "Seedance / Ark Tasks",
            Self::DashscopeVideo => "Wan / DashScope Tasks",
            Self::VertexVeoVideo => "Veo / Vertex AI (Access Token)",
            Self::CliproxyOpenaiVideo => "CLIProxy Video",
            Self::OpenaiChatVideo => "Chat Completions Video",
            Self::EmbeddingApi => "Embeddings API",
            Self::Fastembed => "FastEmbed",
            Self::LocalHash => "Local Hash (Development)",
        }
    }
    pub const fn supports_model_discovery(self) -> bool {
        !matches!(
            self,
            Self::DashscopeImage
                | Self::DashscopeVideo
                | Self::VertexVeoVideo
                | Self::Fastembed
                | Self::LocalHash
        )
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ServiceLimits {
    pub max_reference_images: Option<u32>,
    pub max_duration_secs: Option<u32>,
    pub tools: Option<bool>,
    pub vision: Option<bool>,
    pub last_frame: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TextAdapterOptions {
    pub reasoning_replay: bool,
    pub prompt_cache_options: bool,
    pub native_json_schema: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProviderExecutionIdentity {
    pub owner_user_id: Option<i64>,
    pub provider_id: String,
    pub service_id: String,
    pub provider_revision: i64,
    pub adapter: ModelAdapter,
    pub api_key_required: bool,
    pub connection_id: Option<i64>,
    pub connection_version: Option<i64>,
    pub limits: ServiceLimits,
    pub text_options: TextAdapterOptions,
    pub trusted_internal_origin: Option<String>,
}

impl ProviderExecutionIdentity {
    pub fn validate_cache_options(&self, supplied: bool) -> Result<(), String> {
        if supplied && !self.text_options.prompt_cache_options {
            return Err("该接入服务未启用 prompt_cache_options".into());
        }
        Ok(())
    }
    pub fn validate_caller(&self, user_id: Option<i64>) -> Result<(), String> {
        if self.owner_user_id.is_some() && self.owner_user_id != user_id {
            return Err("模型连接不属于当前调用账号".into());
        }
        Ok(())
    }

    pub fn validate_images(&self, count: usize) -> Result<(), String> {
        if self
            .limits
            .max_reference_images
            .is_some_and(|max| count > max as usize)
        {
            return Err("参考图数量超过接入服务限制".into());
        }
        Ok(())
    }

    pub fn validate_video(
        &self,
        duration: i32,
        images: usize,
        last_frame: bool,
    ) -> Result<(), String> {
        self.validate_images(images)?;
        if duration <= 0
            || self
                .limits
                .max_duration_secs
                .is_some_and(|max| duration as u32 > max)
        {
            return Err("视频时长超过接入服务限制".into());
        }
        if last_frame && self.limits.last_frame == Some(false) {
            return Err("接入服务不支持尾帧".into());
        }
        Ok(())
    }

    pub fn validate_text(&self, tools: bool, vision: bool) -> Result<(), String> {
        if tools && self.limits.tools == Some(false) || vision && self.limits.vision == Some(false)
        {
            return Err("接入服务不支持请求中的工具或图片输入".into());
        }
        Ok(())
    }

    pub fn validate_for(&self, kind: ModelModality) -> Result<(), String> {
        if self.adapter.modality() != kind {
            return Err("模型接入适配器与调用模态不一致".into());
        }
        if self.owner_user_id.is_some_and(|id| id <= 0) || self.provider_revision <= 0 {
            return Err("模型执行账号或厂家版本无效".into());
        }
        for id in [&self.provider_id, &self.service_id] {
            if id.is_empty()
                || id.len() > 80
                || !id.bytes().all(|byte| {
                    byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || matches!(byte, b'-' | b'_')
                })
            {
                return Err("模型执行厂家或服务身份无效".into());
            }
        }
        let valid_connection = match (self.connection_id, self.connection_version) {
            (Some(id), Some(version)) => {
                self.adapter.requires_connection() && id > 0 && version > 0
            }
            (None, None) => !self.adapter.requires_connection(),
            _ => false,
        };
        if !valid_connection {
            return Err("模型执行连接身份或版本无效".into());
        }
        if self.adapter.requires_api_key() && !self.api_key_required {
            return Err("执行配置不能关闭适配器必需的认证".into());
        }
        Ok(())
    }
    pub fn validate_api_key(&self, api_key: Option<&str>) -> Result<(), String> {
        if self.api_key_required && !api_key.is_some_and(|key| !key.trim().is_empty()) {
            return Err("模型连接缺少 API Key".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ModelAdapterDescriptor {
    pub id: ModelAdapter,
    pub display_name: String,
    pub modality: ModelModality,
    pub requires_connection: bool,
    pub requires_api_key: bool,
    pub supports_model_discovery: bool,
    pub limits: ServiceLimits,
    pub min_duration_secs: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn execution_metadata_rejects_mismatched_modality_and_incomplete_connections() {
        let mut identity = ProviderExecutionIdentity {
            owner_user_id: Some(1),
            provider_id: "example".into(),
            service_id: "chat".into(),
            provider_revision: 1,
            adapter: ModelAdapter::LlmChatCompletions,
            api_key_required: true,
            connection_id: Some(1),
            connection_version: Some(1),
            limits: Default::default(),
            text_options: Default::default(),
            trusted_internal_origin: None,
        };
        assert!(identity.validate_for(ModelModality::Llm).is_ok());
        assert!(identity.validate_for(ModelModality::Video).is_err());
        assert!(identity.validate_api_key(None).is_err());
        assert!(identity.validate_api_key(Some("test-key")).is_ok());
        identity.connection_version = None;
        assert!(identity.validate_for(ModelModality::Llm).is_err());
    }
}
