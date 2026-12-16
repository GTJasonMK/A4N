use std::collections::HashSet;

use a4n_error::AppError;
use serde_json::Value;

mod frame;
mod prompt_text;
mod shot;

pub(super) use frame::validate_frame_prompt;
pub use shot::{validate_model_shot, validate_shot};

use a4n_video_contract::prompt_text::PromptTextKind;

pub(super) fn validate_structured_value(value: &Value, field: &str) -> Result<(), AppError> {
    if a4n_domain::json_contract::is_empty_json_value(value) {
        return Err(AppError::InvalidArgument(format!("{field} 不能为空")));
    }
    Ok(())
}

pub(super) fn validate_duration(duration_secs: i32, field: &str) -> Result<(), AppError> {
    if !(1..=60).contains(&duration_secs) {
        return Err(AppError::InvalidArgument(format!(
            "{field} 必须在 1 到 60 秒之间"
        )));
    }
    Ok(())
}

pub(super) fn validate_reference_ids(ids: &[i64], field: &str) -> Result<(), AppError> {
    let mut seen = HashSet::with_capacity(ids.len());
    for (index, id) in ids.iter().copied().enumerate() {
        if id <= 0 {
            return Err(AppError::InvalidArgument(format!(
                "{field}[{index}] 必须为正整数"
            )));
        }
        if !seen.insert(id) {
            return Err(AppError::InvalidArgument(format!(
                "{field} 包含重复 ID：{id}"
            )));
        }
    }
    Ok(())
}
