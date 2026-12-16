use a4n_error::AppError;
use serde::de::DeserializeOwned;

pub fn parse_strict_json_response<T>(raw: &str, context: &str) -> Result<T, AppError>
where
    T: DeserializeOwned,
{
    let trimmed = raw.trim();
    let contract_hint = strict_json_contract_hint(trimmed);
    crate::json_contract::parse_strict_json_value(trimmed)
        .and_then(serde_json::from_value)
        .map_err(|err| {
        let parse_hint = strict_json_parse_error_hint(&err);
        AppError::InvalidArgument(format!(
            "{context} 响应必须是严格 JSON 对象{contract_hint}{parse_hint}: {err}; 输出预览：{}",
            json_response_preview(trimmed)
        ))
    })
}

fn strict_json_parse_error_hint(err: &serde_json::Error) -> &'static str {
    if matches!(err.classify(), serde_json::error::Category::Eof) {
        return "；响应在 JSON 闭合前结束，通常是模型输出被截断、连接提前结束或 max_tokens 不足";
    }
    ""
}

fn strict_json_contract_hint(text: &str) -> &'static str {
    let lower = text.trim_start().to_ascii_lowercase();
    if lower.starts_with("```") {
        return "；检测到 Markdown 代码围栏，严格 JSON 响应必须直接以 JSON 对象开始，不能用 ``` 或 ```json 包裹";
    }
    if lower.starts_with("<antml thinking>")
        || lower.starts_with("<thinking>")
        || lower.starts_with("<think>")
    {
        return "；检测到模型把 thinking/reasoning 标签写入了正文 content，说明当前 LLM/代理没有遵守严格 JSON response_format；请关闭该模型配置的思考输出、降低/禁用 reasoning，或改用支持 JSON mode 的 LLM 配置";
    }
    ""
}

fn json_response_preview(trimmed: &str) -> String {
    if trimmed.is_empty() {
        return "<空响应>".to_string();
    }

    let mut chars = trimmed.chars();
    let mut preview = chars.by_ref().take(240).collect::<String>();
    if chars.next().is_some() {
        preview.push_str("...");
    }
    preview
        .replace('\r', "\\r")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
}
