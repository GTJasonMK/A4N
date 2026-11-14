use super::{
    ModelAdapter, ModelModality, ModelProvider, ProviderService, ServiceLimits, TextAdapterOptions,
    add_service,
};

pub fn is_model_manufacturer(id: &str) -> bool {
    !matches!(
        id,
        "custom"
            | "cliproxy"
            | "newapi"
            | "seedance"
            | "siliconflow"
            | "ollama"
            | "stable-diffusion"
            | "comfyui"
            | "fastembed"
            | "local-hash"
            | "google-vertex"
    )
}

pub fn manufacturer_for_model(kind: ModelModality, model: &str) -> Option<&'static str> {
    let model = model.trim().to_ascii_lowercase();
    if let Some(owner) = super::model_catalog::alias_manufacturer(&model) {
        return Some(owner);
    }
    if let Some((namespace, _)) = model.split_once('/') {
        let owner = match namespace {
            "openai" => Some("openai"),
            "anthropic" => Some("anthropic"),
            "google" => Some("gemini"),
            "xai" => Some("grok"),
            "deepseek-ai" => Some("deepseek"),
            "qwen" | "tongyi-mai" => Some("qwen"),
            "moonshotai" => Some("moonshot"),
            "thudm" | "zai-org" | "zhipu" => Some("zhipu"),
            "bytedance" => Some("doubao"),
            "lightricks" => Some("lightricks"),
            "baai" => Some("baai"),
            "stabilityai" => Some("stability"),
            _ => None,
        };
        if owner.is_some() {
            return owner;
        }
    }
    if model.starts_with("ft:gpt-") {
        return Some("openai");
    }
    if model.starts_with("models/gemini-") || model.starts_with("models/veo-") {
        return Some("gemini");
    }
    if kind == ModelModality::Embedding && model.starts_with("text-embedding-v") {
        return Some("qwen");
    }
    if model.starts_with("gpt-")
        || model.starts_with("chatgpt-")
        || model.starts_with("text-embedding-")
        || model.starts_with("sora-")
        || ["o1", "o3", "o4"]
            .iter()
            .any(|prefix| model == *prefix || model.starts_with(&format!("{prefix}-")))
    {
        return Some("openai");
    }
    if model.starts_with("claude-") {
        return Some("anthropic");
    }
    if model.starts_with("gemini-") || model.starts_with("veo-") || model.starts_with("imagen-") {
        return Some("gemini");
    }
    if model.starts_with("grok-") {
        return Some("grok");
    }
    if model.starts_with("deepseek-") {
        return Some("deepseek");
    }
    if model.starts_with("qwen") || model.starts_with("wan") || model.starts_with("z-image") {
        return Some("qwen");
    }
    if model.starts_with("kimi-") || model.starts_with("moonshot-") {
        return Some("moonshot");
    }
    if model.starts_with("glm-")
        || model.starts_with("cogview-")
        || model.starts_with("cogvideo")
        || model.starts_with("embedding-")
    {
        return Some("zhipu");
    }
    if model.starts_with("doubao-")
        || model.starts_with("seedance-")
        || model.starts_with("seedream-")
        || kind == ModelModality::Video && matches!(model.as_str(), "sd-2" | "sd-2-pro")
    {
        return Some("doubao");
    }
    if model.starts_with("ltx-") {
        return Some("lightricks");
    }
    if model.starts_with("bge") || model.starts_with("baai/") {
        return Some("baai");
    }
    if model.starts_with("stable-diffusion")
        || model.starts_with("stabilityai/")
        || model.starts_with("sdxl")
    {
        return Some("stability");
    }
    None
}

pub fn service_for_adapter(adapter: ModelAdapter) -> String {
    format!("{}-{}", adapter.modality().as_str(), adapter.backend_id())
}

pub(super) fn organize(providers: &mut Vec<ModelProvider>) {
    for (id, name) in [
        ("openai", "OpenAI / ChatGPT"),
        ("anthropic", "Anthropic / Claude"),
        ("gemini", "Google / Gemini / Veo"),
        ("grok", "xAI / Grok"),
        ("qwen", "阿里巴巴 / Qwen / Wan"),
        ("doubao", "字节跳动 / 豆包 / Seedance / Seedream"),
    ] {
        if let Some(provider) = providers.iter_mut().find(|provider| provider.id == id) {
            provider.name = name.into();
        }
    }
    for (id, name, adapter, service_id, url) in [
        (
            "gemini",
            "Google / Gemini / Veo",
            ModelAdapter::VertexVeoVideo,
            "video-vertex",
            None,
        ),
        (
            "gemini",
            "Google / Gemini / Veo",
            ModelAdapter::OpenaiChatImage,
            "image",
            None,
        ),
        (
            "gemini",
            "Google / Gemini / Veo",
            ModelAdapter::EmbeddingApi,
            "embedding",
            None,
        ),
        (
            "grok",
            "xAI / Grok",
            ModelAdapter::CliproxyImage,
            "image",
            Some("https://api.x.ai/v1"),
        ),
        (
            "grok",
            "xAI / Grok",
            ModelAdapter::OpenaiCompatibleVideo,
            "video",
            None,
        ),
        (
            "lightricks",
            "Lightricks / LTX",
            ModelAdapter::OpenaiCompatibleVideo,
            "video",
            None,
        ),
        (
            "baai",
            "北京智源 / BGE",
            ModelAdapter::Fastembed,
            "embedding",
            None,
        ),
        (
            "stability",
            "Stability AI / Stable Diffusion",
            ModelAdapter::StableDiffusion,
            "image",
            Some("http://127.0.0.1:7860"),
        ),
        (
            "openai",
            "OpenAI / ChatGPT",
            ModelAdapter::EmbeddingApi,
            "embedding",
            Some("https://api.openai.com/v1"),
        ),
        (
            "qwen",
            "阿里巴巴 / Qwen / Wan",
            ModelAdapter::EmbeddingApi,
            "embedding",
            Some("https://dashscope.aliyuncs.com/compatible-mode/v1"),
        ),
        (
            "zhipu",
            "智谱 / GLM",
            ModelAdapter::EmbeddingApi,
            "embedding",
            Some("https://open.bigmodel.cn/api/paas/v4"),
        ),
    ] {
        add_service(
            providers,
            id,
            name,
            ProviderService {
                id: service_id.into(),
                name: match adapter.modality() {
                    ModelModality::Llm => "文本",
                    ModelModality::Image => "图片",
                    ModelModality::Video => "视频",
                    ModelModality::Embedding => "Embedding",
                }
                .into(),
                adapter,
                enabled: true,
                api_key_required: adapter.requires_api_key()
                    || adapter.requires_connection() && adapter != ModelAdapter::StableDiffusion,
                default_base_url: url.map(str::to_string),
                trusted_internal_origin: adapter == ModelAdapter::StableDiffusion,
                limits: ServiceLimits::default(),
                text_options: TextAdapterOptions::default(),
                model_presets: Vec::new(),
            },
        );
    }
    for provider in providers
        .iter_mut()
        .filter(|provider| is_model_manufacturer(&provider.id))
    {
        for adapter in [
            ModelAdapter::LlmChatCompletions,
            ModelAdapter::LlmResponses,
            ModelAdapter::OpenaiCompatibleImage,
            ModelAdapter::OpenaiCompatibleImageEdit,
            ModelAdapter::OpenaiChatImage,
            ModelAdapter::CliproxyImage,
            ModelAdapter::OpenaiCompatibleVideo,
            ModelAdapter::OpenaiChatVideo,
            ModelAdapter::NewapiVideo,
            ModelAdapter::Seedance2Video,
            ModelAdapter::CliproxyOpenaiVideo,
            ModelAdapter::EmbeddingApi,
        ] {
            if provider
                .services
                .iter()
                .any(|service| service.adapter == adapter)
                || !provider
                    .services
                    .iter()
                    .any(|service| service.adapter.modality() == adapter.modality())
            {
                continue;
            }
            provider.services.push(ProviderService {
                id: service_for_adapter(adapter),
                name: adapter.display_name().into(),
                adapter,
                enabled: true,
                api_key_required: adapter.requires_api_key()
                    || adapter.modality() == ModelModality::Video,
                default_base_url: None,
                trusted_internal_origin: false,
                limits: ServiceLimits::default(),
                text_options: TextAdapterOptions::default(),
                model_presets: Vec::new(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn models_belong_to_manufacturers_independently_of_transport() {
        for (model, maker) in [
            ("grok-imagine-image-2.0", "grok"),
            ("grok-imagine-video-1.5", "grok"),
            ("z-image-turbo", "qwen"),
            ("ltx-2.3", "lightricks"),
            ("sd-2-fast", "doubao"),
            ("BGESmallZHV15", "baai"),
        ] {
            assert_eq!(
                manufacturer_for_model(ModelModality::Video, model),
                Some(maker)
            );
        }
        assert_eq!(
            manufacturer_for_model(ModelModality::Llm, "unknown-personal-model"),
            None
        );
        assert_eq!(
            manufacturer_for_model(ModelModality::Embedding, "text-embedding-v4"),
            Some("qwen")
        );
        assert_eq!(
            manufacturer_for_model(ModelModality::Embedding, "text-embedding-3-small"),
            Some("openai")
        );
        for id in [
            "seedance",
            "cliproxy",
            "custom",
            "comfyui",
            "ollama",
            "google-vertex",
        ] {
            assert!(!is_model_manufacturer(id));
        }
        let catalog = super::super::builtin_providers();
        assert!(
            catalog
                .iter()
                .all(|provider| is_model_manufacturer(&provider.id))
        );
        assert!(
            catalog
                .iter()
                .find(|provider| provider.id == "doubao")
                .unwrap()
                .services
                .iter()
                .any(|service| service.adapter == ModelAdapter::ArkVideo)
        );
        assert!(
            catalog
                .iter()
                .find(|provider| provider.id == "gemini")
                .unwrap()
                .services
                .iter()
                .any(|service| service.adapter == ModelAdapter::VertexVeoVideo)
        );
    }
}
