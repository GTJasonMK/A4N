use a4n_error::AppError;
use serde_json::{Map, Value, json};

pub(in crate::prompt_context) fn rule_value(
    rules: &Map<String, Value>,
    key: &str,
) -> Result<Value, AppError> {
    rules
        .get(key)
        .cloned()
        .ok_or_else(|| AppError::ConfigError(format!("视频 builder 规则模板缺少必需字段：{key}")))
}

pub(in crate::prompt_context) fn rule_text(
    rules: &Map<String, Value>,
    key: &str,
) -> Result<String, AppError> {
    rule_value(rules, key)?
        .as_str()
        .map(ToString::to_string)
        .ok_or_else(|| {
            AppError::ConfigError(format!("视频 builder 规则模板字段必须是字符串：{key}"))
        })
}

pub(in crate::prompt_context) fn insert_rule_value(
    constraints: &mut Map<String, Value>,
    constraints_key: &str,
    rules: &Map<String, Value>,
    rule_key: &str,
) -> Result<(), AppError> {
    constraints.insert(constraints_key.to_string(), rule_value(rules, rule_key)?);
    Ok(())
}

pub(in crate::prompt_context) fn video_prompt_task(
    rules: &Map<String, Value>,
    name: &str,
    instruction_key: &str,
) -> Result<Value, AppError> {
    Ok(json!({
        "name": name,
        "instruction": rule_text(rules, instruction_key)?
    }))
}
