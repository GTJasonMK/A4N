use a4n_error::AppError;
use serde_json::Value;
use std::sync::atomic::{AtomicI64, Ordering};

pub fn advance_message_watermark(watermark: &AtomicI64, message_id: i64) {
    watermark.fetch_max(message_id, Ordering::Relaxed);
}

pub fn json_u64(value: &Value, key: &str) -> Result<u64, AppError> {
    match value.get(key) {
        None => Ok(0),
        Some(value) => value.as_u64().ok_or_else(|| AppError::InvalidState {
            current: format!("Agent usage.{key} 不是非负整数"),
            operation: "读取 Agent run".into(),
        }),
    }
}

pub fn enum_string<T: serde::Serialize>(value: T) -> String {
    serde_json::to_value(value)
        .expect("Agent policy enum must serialize")
        .as_str()
        .expect("Agent policy enum must serialize to a string")
        .to_string()
}
