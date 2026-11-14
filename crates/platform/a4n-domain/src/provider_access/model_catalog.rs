// Official model references and the catalog audit date are maintained in docs/development/model-provider-access.zh.md.
const MODEL_ALIASES: &[(&str, &str, &str)] =
    &[("doubao-seedance-2-0-fast-260128", "sd-2-fast", "doubao")];

pub(super) fn aliases(model: &str) -> Vec<String> {
    MODEL_ALIASES
        .iter()
        .filter(|(canonical, _, _)| *canonical == model)
        .map(|(_, alias, _)| (*alias).to_string())
        .collect()
}

pub(super) fn alias_manufacturer(model: &str) -> Option<&'static str> {
    MODEL_ALIASES
        .iter()
        .find(|(_, alias, _)| alias.eq_ignore_ascii_case(model))
        .map(|(_, _, owner)| *owner)
}

pub(super) fn text_models(provider: &str) -> Vec<(&'static str, &'static str)> {
    let primary: &[(&str, &str)] = match provider {
        "openai" => &[
            ("gpt-6.1-sol", "GPT-6.1 Sol"),
            ("gpt-6-astra", "GPT-6 Astra"),
            ("gpt-6.1-terra", "GPT-6.1 Terra"),
            ("gpt-6-luna", "GPT-6 Luna"),
            ("gpt-6-sol", "GPT-6 Sol"),
            ("gpt-5.6-sol", "GPT-5.6 Sol"),
            ("gpt-5.6-terra", "GPT-5.6 Terra"),
            ("gpt-5.6-luna", "GPT-5.6 Luna"),
            ("gpt-5.5", "GPT-5.5"),
            ("gpt-5.5-pro", "GPT-5.5 Pro"),
            ("gpt-5.4", "GPT-5.4"),
            ("gpt-5.4-pro", "GPT-5.4 Pro"),
            ("gpt-5.4-mini", "GPT-5.4 mini"),
            ("gpt-5.2", "GPT-5.2"),
            ("gpt-5.2-pro", "GPT-5.2 Pro"),
            ("gpt-oss-120b", "GPT OSS 120B"),
            ("gpt-oss-20b", "GPT OSS 20B"),
        ],
        "anthropic" => &[
            ("claude-sonnet-5-5", "Claude Sonnet 5.5"),
            ("claude-opus-5-5", "Claude Opus 5.5"),
            ("claude-haiku-5-5", "Claude Haiku 5.5"),
            ("claude-fable-5-2", "Claude Fable 5.2"),
            ("claude-mythos-5-2", "Claude Mythos 5.2"),
            ("claude-fable-5-1", "Claude Fable 5.1"),
            ("claude-mythos-5-1", "Claude Mythos 5.1"),
            ("claude-fable-5", "Claude Fable 5"),
            ("claude-mythos-5", "Claude Mythos 5"),
            ("claude-opus-5", "Claude Opus 5"),
            ("claude-sonnet-5", "Claude Sonnet 5"),
            ("claude-opus-4-8", "Claude Opus 4.8"),
            ("claude-opus-4-7", "Claude Opus 4.7"),
            ("claude-opus-4-6", "Claude Opus 4.6"),
            ("claude-opus-4-5", "Claude Opus 4.5"),
            ("claude-sonnet-4-6", "Claude Sonnet 4.6"),
            ("claude-sonnet-4-5", "Claude Sonnet 4.5"),
            ("claude-haiku-4-5", "Claude Haiku 4.5"),
        ],
        "gemini" => &[
            ("gemini-4-carbon", "Gemini 4 Carbon"),
            ("gemini-4-argon", "Gemini 4 Argon"),
            ("gemini-4-hydrogen", "Gemini 4 Hydrogen"),
            ("gemini-3.8-flash", "Gemini 3.8 Flash"),
            ("gemini-3.6-flash", "Gemini 3.6 Flash"),
            ("gemini-3.5-flash-lite", "Gemini 3.5 Flash Lite"),
            ("gemini-3.1-flash-lite", "Gemini 3.1 Flash Lite"),
            ("gemini-3.1-pro-preview", "Gemini 3.1 Pro Preview"),
            ("gemini-3-flash-preview", "Gemini 3 Flash Preview"),
            ("gemini-2.5-pro", "Gemini 2.5 Pro"),
            ("gemini-2.5-flash", "Gemini 2.5 Flash"),
            ("gemini-2.5-flash-lite", "Gemini 2.5 Flash Lite"),
        ],
        "grok" => &[
            ("grok-4.7", "Grok 4.7"),
            ("grok-4.6", "Grok 4.6"),
            ("grok-4.5", "Grok 4.5"),
            ("grok-4.3", "Grok 4.3"),
            ("grok-4.20-0309-reasoning", "Grok 4.20 Reasoning"),
            ("grok-4.20-0309-non-reasoning", "Grok 4.20 Non Reasoning"),
            ("grok-build-0.1", "Grok Build 0.1"),
        ],
        "deepseek" => &[
            ("deepseek-flash", "DeepSeek Flash"),
            ("deepseek-v4-pro", "DeepSeek V4 Pro"),
            ("deepseek-v4-flash", "DeepSeek V4 Flash"),
            ("deepseek-v4-flash-vision-exp", "DeepSeek V4 Flash Vision"),
        ],
        "qwen" => &[
            ("qwen4-max-preview", "Qwen 4 Max Preview"),
            ("qwen3.7-plus", "Qwen 3.7 Plus"),
            ("qwen3.8-flash", "Qwen 3.8 Flash"),
            ("qwen3.8-omni-flash", "Qwen 3.8 Omni Flash"),
            ("qwen3.5-omni-plus", "Qwen 3.5 Omni Plus"),
        ],
        "moonshot" => &[
            ("kimi-k3.1-pro", "Kimi K3.1 Pro"),
            ("kimi-k3.1-pro-highspeed", "Kimi K3.1 Pro Highspeed"),
        ],
        "zhipu" => &[
            ("glm-5.3", "GLM-5.3"),
            ("glm-5.3-flash", "GLM-5.3 Flash"),
            ("glm-5.2", "GLM-5.2"),
            ("glm-4.7", "GLM-4.7"),
        ],
        "doubao" => &[
            ("doubao-seed-2-1-pro-260915", "豆包 Seed 2.1 Pro"),
            ("doubao-seed-2-1-lite-260915", "豆包 Seed 2.1 Lite"),
            ("doubao-seed-2-1-turbo-260628", "豆包 Seed 2.1 Turbo"),
            ("doubao-seed-2-1-pro-260628", "豆包 Seed 2.1 Pro 260628"),
            ("doubao-seed-2-0-pro-260215", "豆包 Seed 2.0 Pro"),
            ("doubao-seed-2-0-lite-260428", "豆包 Seed 2.0 Lite"),
            ("doubao-seed-2-0-mini-260428", "豆包 Seed 2.0 Mini"),
            ("doubao-seed-2-0-lite-260215", "豆包 Seed 2.0 Lite 260215"),
            ("doubao-seed-2-0-mini-260215", "豆包 Seed 2.0 Mini 260215"),
            (
                "doubao-seed-2-0-code-preview-260215",
                "豆包 Seed 2.0 Code Preview",
            ),
            ("doubao-seed-character-260628", "豆包 Seed Character"),
            ("doubao-seed-character-251128", "豆包 Seed Character 251128"),
            ("doubao-seed-translation-250915", "豆包 Seed Translation"),
        ],
        _ => &[],
    };
    let additional: &[&str] = match provider {
        "qwen" => &[
            "qwen3.8-max",
            "qwen3.8-max-0902",
            "qwen3.8-2.4t-a95b",
            "qwen3.8-27b",
            "qwen3.7-max",
            "qwen3.7-max-preview",
            "qwen3.7-flash",
            "qwen3.6-plus",
            "qwen3.6-flash",
            "qwen3.6-27b",
            "qwen3.6-35b-a3b",
            "qwen3.5-plus",
            "qwen3.5-flash",
            "qwen3.5-omni-flash",
            "qwen3.5-397b-a17b",
            "qwen3.5-122b-a10b",
            "qwen3.5-35b-a3b",
            "qwen3.5-27b",
            "qwen3-vl-plus",
            "qwen3-coder-flash",
            "qwen3-omni-flash",
            "qwen3.5-ocr",
            "qwen-vl-ocr",
            "qwen-plus",
            "qwen-plus-latest",
            "qwen-max",
            "qwen-long",
            "qwen-flash",
            "qwen-doc-turbo",
            "qwen-plus-character",
            "qwen-plus-character-ja",
            "qwen-flash-character",
            "qwen-mt-plus",
            "qwen-mt-flash",
            "qwen-mt-lite",
            "qwen-mt-uni",
            "qwen3.7-plus-2026-05-26",
            "qwen3.7-max-2026-06-08",
            "qwen3.7-max-2026-05-20",
            "qwen3.7-max-2026-05-17",
            "qwen3.7-flash-2026-07-15",
            "qwen3.6-plus-2026-04-02",
            "qwen3.6-flash-2026-04-16",
            "qwen3.5-plus-2026-04-20",
            "qwen3.5-plus-2026-02-15",
            "qwen3.5-flash-2026-02-23",
            "qwen3.5-omni-plus-2026-03-15",
            "qwen3.5-omni-flash-2026-03-15",
            "qwen3-coder-flash-2025-07-28",
            "qwen-plus-2025-12-01",
            "qwen-plus-2025-07-14",
            "qwen-plus-2025-04-28",
            "qwen-plus-2025-01-25",
            "qwen-plus-2025-01-12",
            "qwen-plus-2024-12-20",
            "qwen-flash-2025-07-28",
            "qwen-flash-character-2026-02-26",
            "qwen-vl-ocr-2025-11-20",
            "qwen-vl-ocr-2024-10-28",
        ],
        "moonshot" => &[
            "kimi-k3",
            "kimi-k2.7-code",
            "kimi-k2.7-code-highspeed",
            "kimi-k2.6",
            "kimi-k2.5",
        ],
        _ => &[],
    };
    let mut models = primary.to_vec();
    models.extend(additional.iter().map(|model| (*model, *model)));
    models
}
