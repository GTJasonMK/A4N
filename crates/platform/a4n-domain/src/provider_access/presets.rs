use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{ModelModality, ModelProvider};
use crate::image::{ImageSize, validate_image_sizes};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProviderModelPreset {
    pub model: String,
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub parameters: ProviderModelPresetParameters,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(tag = "modality", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProviderModelPresetParameters {
    Llm {
        max_context_tokens: i32,
        max_output_tokens: i32,
        extra_body_json: Option<Value>,
    },
    Image {
        supported_sizes: Vec<ImageSize>,
    },
    Embedding {
        dimension: i32,
        batch_size: i32,
    },
    Video {
        default_width: i32,
        default_height: i32,
        default_duration_secs: i32,
        min_duration_secs: i32,
        max_duration_secs: i32,
        default_fps: i32,
        supported_durations: Vec<i32>,
    },
}

impl ProviderModelPreset {
    pub fn validate(&self, modality: ModelModality) -> Result<(), String> {
        if self.model.trim().is_empty()
            || self.model != self.model.trim()
            || self.model.len() > 256
            || self.name.trim().is_empty()
            || self.name.len() > 256
        {
            return Err("模型预设名称或模型 ID 无效".into());
        }
        if self.aliases.len() > 64
            || self
                .aliases
                .iter()
                .any(|alias| alias.is_empty() || alias != alias.trim() || alias.len() > 256)
        {
            return Err("模型调用别名无效".into());
        }
        match &self.parameters {
            ProviderModelPresetParameters::Llm {
                max_context_tokens,
                max_output_tokens,
                extra_body_json,
            } if modality == ModelModality::Llm => {
                if *max_output_tokens <= 0 || max_context_tokens < max_output_tokens {
                    return Err("文本模型预设的上下文或输出预算无效".into());
                }
                if let Some(value) = extra_body_json {
                    let options = value.as_object().ok_or("模型预设请求选项必须是对象")?;
                    if options.keys().any(|key| {
                        crate::llm::LLM_RESERVED_REQUEST_OPTION_KEYS
                            .contains(&key.to_ascii_lowercase().as_str())
                            || [
                                "api_key",
                                "api_key_encrypted",
                                "base_url",
                                "binding",
                                "authorization",
                            ]
                            .contains(&key.to_ascii_lowercase().as_str())
                    }) {
                        return Err("模型预设请求选项不能覆盖连接、凭证或业务控制字段".into());
                    }
                }
            }
            ProviderModelPresetParameters::Image { supported_sizes }
                if modality == ModelModality::Image =>
            {
                validate_image_sizes(supported_sizes)?;
            }
            ProviderModelPresetParameters::Embedding {
                dimension,
                batch_size,
            } if modality == ModelModality::Embedding => {
                if *dimension <= 0 || *batch_size <= 0 {
                    return Err("Embedding 模型预设的维度或批量大小无效".into());
                }
            }
            ProviderModelPresetParameters::Video {
                default_width,
                default_height,
                default_duration_secs,
                min_duration_secs,
                max_duration_secs,
                default_fps,
                supported_durations,
            } if modality == ModelModality::Video => {
                if *default_width <= 0
                    || *default_height <= 0
                    || !(1..=120).contains(default_fps)
                    || *min_duration_secs <= 0
                    || min_duration_secs > default_duration_secs
                    || default_duration_secs > max_duration_secs
                    || supported_durations.iter().any(|duration| {
                        duration < min_duration_secs || duration > max_duration_secs
                    })
                    || !supported_durations.is_empty()
                        && !supported_durations.contains(default_duration_secs)
                {
                    return Err("视频模型预设的尺寸、帧率或时长无效".into());
                }
            }
            _ => return Err("模型预设与接入服务模态不一致".into()),
        }
        Ok(())
    }
}

fn llm(model: &str, name: &str) -> ProviderModelPreset {
    ProviderModelPreset {
        model: model.into(),
        name: name.into(),
        aliases: super::model_catalog::aliases(model),
        parameters: ProviderModelPresetParameters::Llm {
            max_context_tokens: 32768,
            max_output_tokens: 4096,
            extra_body_json: None,
        },
    }
}

fn image(model: &str, name: &str, sizes: &[(i32, i32)]) -> ProviderModelPreset {
    ProviderModelPreset {
        model: model.into(),
        name: name.into(),
        aliases: super::model_catalog::aliases(model),
        parameters: ProviderModelPresetParameters::Image {
            supported_sizes: sizes
                .iter()
                .map(|(width, height)| ImageSize::new(*width, *height))
                .collect(),
        },
    }
}

fn video(
    model: &str,
    name: &str,
    min: i32,
    max: i32,
    duration: i32,
    durations: &[i32],
) -> ProviderModelPreset {
    ProviderModelPreset {
        model: model.into(),
        name: name.into(),
        aliases: super::model_catalog::aliases(model),
        parameters: ProviderModelPresetParameters::Video {
            default_width: 1280,
            default_height: 720,
            default_duration_secs: duration,
            min_duration_secs: min,
            max_duration_secs: max,
            default_fps: 24,
            supported_durations: durations.into(),
        },
    }
}

fn embedding(model: &str, name: &str, dimension: i32) -> ProviderModelPreset {
    ProviderModelPreset {
        model: model.into(),
        name: name.into(),
        aliases: super::model_catalog::aliases(model),
        parameters: ProviderModelPresetParameters::Embedding {
            dimension,
            batch_size: 16,
        },
    }
}

pub(super) fn configure_builtin_presets(providers: &mut [ModelProvider]) {
    for provider in providers {
        if provider.id == "openai" {
            provider.name = "OpenAI / ChatGPT".into();
        }
        for service in &mut provider.services {
            if service.adapter.modality() == ModelModality::Llm {
                service.model_presets = super::model_catalog::text_models(&provider.id)
                    .iter()
                    .filter(|(model, _)| {
                        provider.id != "openai"
                            || service.adapter != super::ModelAdapter::LlmChatCompletions
                            || !model.ends_with("-pro")
                    })
                    .map(|(model, name)| llm(model, name))
                    .collect();
                continue;
            }
            service.model_presets = match (provider.id.as_str(), service.id.as_str()) {
                ("openai", "image") => [
                    image(
                        "gpt-image-2.6-sunburst",
                        "GPT Image 2.6 Sunburst",
                        &[(1024, 1024), (1536, 1024), (1024, 1536)],
                    ),
                    image(
                        "gpt-image-2.6-flare",
                        "GPT Image 2.6 Flare",
                        &[(1024, 1024), (1536, 1024), (1024, 1536)],
                    ),
                    image(
                        "gpt-image-2.5-sunburst",
                        "GPT Image 2.5 Sunburst",
                        &[(1024, 1024), (1536, 1024), (1024, 1536)],
                    ),
                    image(
                        "gpt-image-2.5-flare",
                        "GPT Image 2.5 Flare",
                        &[(1024, 1024), (1536, 1024), (1024, 1536)],
                    ),
                ]
                .into(),
                ("gemini", "image") => [
                    ("gemini-nano-banana-2.1", "Nano Banana 2.1"),
                    ("gemini-3.1-flash-image", "Nano Banana 2"),
                    ("gemini-3.1-flash-lite-image", "Nano Banana 2 Lite"),
                    ("gemini-3-pro-image", "Nano Banana Pro"),
                    ("gemini-2.5-flash-image", "Nano Banana"),
                    ("imagen-4.0-generate", "Imagen 4"),
                ]
                .map(|(model, name)| {
                    image(model, name, &[(1024, 1024), (1536, 1024), (1024, 1536)])
                })
                .into(),
                ("doubao", "image") => [
                    ("doubao-seedream-5-5-261028", "Seedream 5.5"),
                    ("doubao-seedream-5-0-pro-260628", "Seedream 5.0 Pro"),
                    ("doubao-seedream-5-0-flash-260915", "Seedream 5.0 Flash"),
                    ("doubao-seedream-5-0-260128", "Seedream 5.0"),
                    ("doubao-seedream-5-0-lite-260128", "Seedream 5.0 Lite"),
                    ("doubao-seedream-4-5-251128", "Seedream 4.5"),
                    ("doubao-seedream-4-0-250828", "Seedream 4.0"),
                ]
                .map(|(model, name)| {
                    image(model, name, &[(2048, 2048), (2560, 1440), (1440, 2560)])
                })
                .into(),
                ("qwen", "image") => [
                    image(
                        "qwen-image-3.0",
                        "Qwen Image 3.0",
                        &[(1024, 1024), (2048, 2048), (1536, 1024), (1024, 1536)],
                    ),
                    image(
                        "qwen-image-2.1-pro",
                        "Qwen Image 2.1 Pro",
                        &[(1024, 1024), (2048, 2048), (1536, 1024), (1024, 1536)],
                    ),
                    image(
                        "qwen-image-2.1-turbo",
                        "Qwen Image 2.1 Turbo",
                        &[(1024, 1024), (2048, 2048), (1536, 1024), (1024, 1536)],
                    ),
                    image(
                        "qwen-image-2.0-pro-2026-06-22",
                        "Qwen Image 2.0 Pro 260622",
                        &[(1024, 1024), (2048, 2048), (1536, 1024), (1024, 1536)],
                    ),
                    image(
                        "qwen-image-2.0-pro-2026-04-22",
                        "Qwen Image 2.0 Pro 260422",
                        &[(1024, 1024), (2048, 2048), (1536, 1024), (1024, 1536)],
                    ),
                    image(
                        "qwen-image-2.0-pro-2026-03-03",
                        "Qwen Image 2.0 Pro 260303",
                        &[(1024, 1024), (2048, 2048), (1536, 1024), (1024, 1536)],
                    ),
                    image(
                        "qwen-image-2.0-2026-03-03",
                        "Qwen Image 2.0 260303",
                        &[(1024, 1024), (2048, 2048), (1536, 1024), (1024, 1536)],
                    ),
                    image(
                        "qwen-image-3.0-pro",
                        "Qwen Image 3.0 Pro",
                        &[(1024, 1024), (2048, 2048), (1536, 1024), (1024, 1536)],
                    ),
                    image(
                        "qwen-image-2.0-pro",
                        "Qwen Image 2.0 Pro",
                        &[(1024, 1024), (2048, 2048), (1536, 1024), (1024, 1536)],
                    ),
                    image(
                        "qwen-image-2.0",
                        "Qwen Image 2.0",
                        &[(1024, 1024), (2048, 2048), (1536, 1024), (1024, 1536)],
                    ),
                ]
                .into(),
                ("doubao", "video") => [
                    video("doubao-seedance-2-5-260628", "Seedance 2.5", 4, 15, 5, &[]),
                    video("doubao-seedance-2-0-260128", "Seedance 2.0", 4, 15, 5, &[]),
                    video(
                        "doubao-seedance-2-0-fast-260128",
                        "Seedance 2.0 Fast",
                        4,
                        15,
                        5,
                        &[],
                    ),
                    video(
                        "doubao-seedance-2-0-mini-260615",
                        "Seedance 2.0 Mini",
                        4,
                        15,
                        5,
                        &[],
                    ),
                    video(
                        "doubao-seedance-1-0-pro-250528",
                        "Seedance 1.0 Pro",
                        4,
                        12,
                        5,
                        &[],
                    ),
                    video(
                        "doubao-seedance-1-0-pro-fast-251015",
                        "Seedance 1.0 Pro Fast",
                        4,
                        12,
                        5,
                        &[],
                    ),
                ]
                .into(),
                ("qwen", "video") => vec![
                    video("wan2.7-t2v", "Wan 2.7 文生视频", 2, 15, 5, &[]),
                    video(
                        "wan2.7-t2v-2026-06-12",
                        "Wan 2.7 文生视频 260612",
                        2,
                        15,
                        5,
                        &[],
                    ),
                    video(
                        "wan2.7-t2v-2026-04-25",
                        "Wan 2.7 文生视频 260425",
                        2,
                        15,
                        5,
                        &[],
                    ),
                    video("wan2.7-i2v", "Wan 2.7 图生视频", 2, 15, 5, &[]),
                    video("wan2.7-i2v-2026-04-25", "Wan 2.7 图生视频", 2, 15, 5, &[]),
                ],
                ("gemini", "video-vertex") | ("google-vertex", "video") => [
                    video("veo-3.1-generate-001", "Veo 3.1", 4, 8, 8, &[4, 6, 8]),
                    video(
                        "veo-3.1-fast-generate-001",
                        "Veo 3.1 Fast",
                        4,
                        8,
                        8,
                        &[4, 6, 8],
                    ),
                ]
                .into(),
                ("gemini", "video") => vec![
                    video("veo-3.1-generate-preview", "Veo 3.1", 4, 8, 8, &[4, 6, 8]),
                    video(
                        "veo-3.1-fast-generate-preview",
                        "Veo 3.1 Fast",
                        4,
                        8,
                        8,
                        &[4, 6, 8],
                    ),
                    video("veo-3.0-generate-001", "Veo 3.0", 4, 8, 8, &[4, 6, 8]),
                    video(
                        "veo-3.0-fast-generate-001",
                        "Veo 3.0 Fast",
                        4,
                        8,
                        8,
                        &[4, 6, 8],
                    ),
                    video("veo-2.0-generate-001", "Veo 2.0", 5, 8, 8, &[]),
                ],
                ("grok", "image") => ["grok-imagine-image-2.0", "grok-imagine-image"]
                    .map(|model| image(model, model, &[(1024, 1024), (1536, 1024), (1024, 1536)]))
                    .into(),
                ("grok", "video") => [
                    "grok-imagine-video-1.5",
                    "grok-imagine-video-1.5-lite",
                    "grok-imagine-video",
                ]
                .map(|model| video(model, model, 1, 15, 5, &[]))
                .into(),
                ("lightricks", "video") => ["ltx-2.3", "ltx-2", "ltx-video"]
                    .map(|model| video(model, model, 1, 20, 5, &[]))
                    .into(),
                ("stability", "image") => [
                    "stable-diffusion-3.5-large",
                    "stable-diffusion-3.5-large-turbo",
                    "stable-diffusion-3.5-medium",
                    "stable-diffusion-xl-base-1.0",
                    "stable-diffusion-v1-5",
                ]
                .map(|model| image(model, model, &[(1024, 1024), (768, 768), (512, 512)]))
                .into(),
                ("openai", "embedding") => vec![
                    embedding("text-embedding-3-small", "text-embedding-3-small", 1536),
                    embedding("text-embedding-3-large", "text-embedding-3-large", 3072),
                    embedding("text-embedding-ada-002", "text-embedding-ada-002", 1536),
                ],
                ("gemini", "embedding") => vec![
                    embedding("gemini-embedding-2", "Gemini Embedding 2", 3072),
                    embedding("gemini-embedding-001", "Gemini Embedding", 3072),
                ],
                ("qwen", "embedding") => vec![
                    embedding("text-embedding-v4", "text-embedding-v4", 1024),
                    embedding("text-embedding-v3", "text-embedding-v3", 1024),
                    embedding("qwen3.7-text-embedding", "Qwen 3.7 Embedding", 1024),
                    embedding(
                        "qwen3.7-text-embedding-flash",
                        "Qwen 3.7 Embedding Flash",
                        1024,
                    ),
                ],
                ("zhipu", "embedding") => vec![
                    embedding("embedding-3", "GLM Embedding 3", 2048),
                    embedding("embedding-2", "GLM Embedding 2", 1024),
                ],
                ("baai", "embedding") => vec![
                    embedding("BGESmallZHV15", "BGE Small 中文 v1.5", 512),
                    embedding("BGELargeZHV15", "BGE Large 中文 v1.5", 1024),
                    embedding("BGESmallENV15", "BGE Small 英文 v1.5", 384),
                    embedding("BGEBaseENV15", "BGE Base 英文 v1.5", 768),
                    embedding("BGELargeENV15", "BGE Large 英文 v1.5", 1024),
                    embedding("BGESmallENV15Q", "BGE Small 英文 v1.5（量化）", 384),
                    embedding("BGEBaseENV15Q", "BGE Base 英文 v1.5（量化）", 768),
                    embedding("BGELargeENV15Q", "BGE Large 英文 v1.5（量化）", 1024),
                    embedding("BGEM3", "BGE M3", 1024),
                ],
                _ => Vec::new(),
            };
        }
        let defaults = provider
            .services
            .iter()
            .filter(|service| !service.model_presets.is_empty())
            .map(|service| (service.adapter.modality(), service.model_presets.clone()))
            .collect::<Vec<_>>();
        for service in &mut provider.services {
            if service.model_presets.is_empty()
                && let Some((_, presets)) = defaults
                    .iter()
                    .find(|(kind, _)| *kind == service.adapter.modality())
            {
                service.model_presets = presets.clone();
            }
            if provider.id == "qwen"
                && matches!(
                    service.adapter,
                    super::ModelAdapter::OpenaiCompatibleImage
                        | super::ModelAdapter::OpenaiCompatibleImageEdit
                        | super::ModelAdapter::CliproxyImage
                        | super::ModelAdapter::OpenaiChatImage
                )
            {
                for model in [
                    "z-image-turbo",
                    "wan2.7-image-pro",
                    "wan2.7-image",
                    "wan2.6-t2i",
                    "wan2.6-image",
                    "wan2.5-t2i-preview",
                    "wan2.2-t2i-plus",
                    "wan2.2-t2i-flash",
                    "wan2.1-t2i-plus",
                    "wan2.1-t2i-turbo",
                    "wanx2.0-t2i-turbo",
                ] {
                    service.model_presets.push(image(
                        model,
                        model,
                        &[(1024, 1024), (1536, 1024), (1024, 1536)],
                    ));
                }
            }
            if provider.id == "qwen"
                && matches!(
                    service.adapter,
                    super::ModelAdapter::OpenaiCompatibleVideo
                        | super::ModelAdapter::CliproxyOpenaiVideo
                        | super::ModelAdapter::NewapiVideo
                        | super::ModelAdapter::OpenaiChatVideo
                )
            {
                for model in [
                    "wan3.0-video",
                    "wan3.0-video-prime",
                    "wan2.7-r2v",
                    "wan2.7-r2v-2026-06-12",
                    "wan2.7-videoedit",
                    "wan2.6-t2v",
                    "wan2.6-i2v",
                    "wan2.6-i2v-flash",
                    "wan2.6-r2v",
                    "wan2.6-r2v-flash",
                    "wan2.5-t2v-preview",
                    "wan2.5-i2v-preview",
                    "wan2.2-t2v-plus",
                    "wan2.2-i2v-plus",
                    "wan2.2-i2v-flash",
                    "wan2.2-kf2v-flash",
                    "wan2.1-t2v-plus",
                    "wan2.1-t2v-turbo",
                    "wan2.1-i2v-plus",
                    "wan2.1-i2v-turbo",
                    "wan2.1-kf2v-plus",
                ] {
                    service
                        .model_presets
                        .push(video(model, model, 5, 5, 5, &[5]));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets_reject_wrong_modalities_and_credential_overrides() {
        let mut preset = llm("test", "Test");
        assert!(preset.validate(ModelModality::Image).is_err());
        if let ProviderModelPresetParameters::Llm {
            extra_body_json, ..
        } = &mut preset.parameters
        {
            *extra_body_json = Some(serde_json::json!({"api_key":"forbidden"}));
        }
        assert!(preset.validate(ModelModality::Llm).is_err());
        assert!(
            video("test", "Test", 4, 8, 5, &[4, 6, 8])
                .validate(ModelModality::Video)
                .is_err()
        );
    }
}
