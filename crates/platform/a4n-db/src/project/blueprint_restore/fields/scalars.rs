use serde_json::Value;

use crate::project::blueprint_restore::BlueprintRestoreError;

pub(in crate::project::blueprint_restore) fn reject_unknown_blueprint_snapshot_fields(
    value: &Value,
    allowed: &[&str],
    label: &str,
) -> Result<(), BlueprintRestoreError> {
    let object = value
        .as_object()
        .ok_or_else(|| BlueprintRestoreError::invalid_snapshot(format!("{label} 必须是对象")))?;
    if let Some(field) = object
        .keys()
        .find(|field| !allowed.contains(&field.as_str()))
    {
        return Err(BlueprintRestoreError::invalid_snapshot(format!(
            "{label} 包含未知字段: {field}"
        )));
    }
    Ok(())
}

pub(in crate::project::blueprint_restore) fn required_blueprint_snapshot_string(
    value: &Value,
    key: &str,
    label: &str,
) -> Result<String, BlueprintRestoreError> {
    optional_blueprint_snapshot_string(value, key, label)?.ok_or_else(|| {
        BlueprintRestoreError::invalid_snapshot(format!("{label} 缺少必填字符串字段: {key}"))
    })
}

pub(in crate::project::blueprint_restore) fn optional_blueprint_snapshot_string(
    value: &Value,
    key: &str,
    label: &str,
) -> Result<Option<String>, BlueprintRestoreError> {
    match value.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            let text = text.trim();
            if text.is_empty() {
                Ok(None)
            } else {
                Ok(Some(text.to_string()))
            }
        }
        Some(_) => Err(BlueprintRestoreError::invalid_snapshot(format!(
            "{label}.{key} 必须是字符串"
        ))),
    }
}

fn optional_blueprint_snapshot_i32(
    value: &Value,
    key: &str,
    label: &str,
) -> Result<Option<i32>, BlueprintRestoreError> {
    match value.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(raw) => {
            let number = raw.as_i64().ok_or_else(|| {
                BlueprintRestoreError::invalid_snapshot(format!("{label}.{key} 必须是整数"))
            })?;
            i32::try_from(number).map(Some).map_err(|_| {
                BlueprintRestoreError::invalid_snapshot(format!(
                    "{label}.{key} 超出 i32 范围: {number}"
                ))
            })
        }
    }
}

pub(in crate::project::blueprint_restore) fn optional_blueprint_snapshot_strength(
    value: &Value,
    key: &str,
    label: &str,
) -> Result<Option<i32>, BlueprintRestoreError> {
    let Some(strength) = optional_blueprint_snapshot_i32(value, key, label)? else {
        return Ok(None);
    };
    if !(1..=10).contains(&strength) {
        return Err(BlueprintRestoreError::invalid_snapshot(format!(
            "{label}.{key} 必须在 1 到 10 之间"
        )));
    }
    Ok(Some(strength))
}

pub(in crate::project::blueprint_restore) fn optional_blueprint_snapshot_json(
    value: &Value,
    key: &str,
) -> Option<Value> {
    value.get(key).filter(|item| !item.is_null()).cloned()
}
