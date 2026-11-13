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

pub(super) fn configure_builtin_presets(providers: &mut [ModelProvider]) {
    for provider in providers {
        if provider.id == "openai" {
            provider.name = "OpenAI / ChatGPT".into();
        }
        for service in &mut provider.services {
            service.model_presets = match (provider.id.as_str(), service.id.as_str()) {
                ("openai", "responses") => [
                    ("gpt-6.1-sol", "GPT-6.1 Sol"),
                    ("gpt-6-astra", "GPT-6 Astra"),
                    ("gpt-6-luna", "GPT-6 Luna"),
                    ("gpt-6.1-terra", "GPT-6.1 Terra"),
                ]
                .map(|(model, name)| llm(model, name))
                .into(),
                ("anthropic", "text") => [
                    ("claude-sonnet-5-5", "Claude Sonnet 5.5"),
                    ("claude-opus-5-5", "Claude Opus 5.5"),
                    ("claude-haiku-5-5", "Claude Haiku 5.5"),
                    ("claude-fable-5-2", "Claude Fable 5.2"),
                ]
                .map(|(model, name)| llm(model, name))
                .into(),
                ("gemini", "text") => [
                    ("gemini-3.8-flash", "Gemini 3.8 Flash"),
                    ("gemini-3.6-flash", "Gemini 3.6 Flash"),
                    ("gemini-3.5-flash-lite", "Gemini 3.5 Flash Lite"),
                ]
                .map(|(model, name)| llm(model, name))
                .into(),
                ("grok", "text") => vec![llm("grok-4.7", "Grok 4.7")],
                ("deepseek", "text") => [
                    llm("deepseek-flash", "DeepSeek Flash"),
                    llm("deepseek-v4-pro", "DeepSeek V4 Pro"),
                ]
                .into(),
                ("qwen", "text") => [
                    llm("qwen3.7-plus", "Qwen 3.7 Plus"),
                    llm("qwen3.8-flash", "Qwen 3.8 Flash"),
                ]
                .into(),
                ("moonshot", "text") => [
                    llm("kimi-k3.1-pro", "Kimi K3.1 Pro"),
                    llm("kimi-k3.1-pro-highspeed", "Kimi K3.1 Pro Highspeed"),
                ]
                .into(),
                ("zhipu", "text") => [llm("glm-5.3", "GLM-5.3"), llm("glm-4.7", "GLM-4.7")].into(),
                ("openai", "image") => [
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
                ("doubao", "image") => vec![image(
                    "doubao-seedream-5-5-261028",
                    "Seedream 5.5",
                    &[(2048, 2048), (2560, 1440), (1440, 2560)],
                )],
                ("qwen", "image") => [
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
                ]
                .into(),
                ("qwen", "video") => vec![
                    video("wan2.7-t2v", "Wan 2.7 文生视频", 2, 15, 5, &[]),
                    video("wan2.7-i2v-2026-04-25", "Wan 2.7 图生视频", 2, 15, 5, &[]),
                ],
                ("google-vertex", "video") => [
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
                _ => Vec::new(),
            };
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
