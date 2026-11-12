use a4n_error::AppError;
use serde_json::Value;

use super::required_field;

pub(in crate::blueprint::json) fn required_string(
    json: &Value,
    key: &str,
    context: &str,
) -> Result<String, AppError> {
    let text = required_field(json, key, context)?
        .as_str()
        .ok_or_else(|| AppError::InvalidArgument(format!("{context}.{key} 必须是字符串")))?
        .trim();
    if text.is_empty() {
        return Err(AppError::InvalidArgument(format!(
            "{context}.{key} 不能为空"
        )));
    }
    Ok(text.to_string())
}
