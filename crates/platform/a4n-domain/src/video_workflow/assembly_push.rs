use super::{
    ASSEMBLY_PUSH_STATUS_ACCEPTED, ASSEMBLY_PUSH_STATUS_PENDING, ASSEMBLY_PUSH_STATUS_REJECTED,
    VIDEO_STATUS_COMPLETED, VIDEO_STATUS_PENDING, VIDEO_STATUS_RUNNING,
};
use serde_json::{Map, Value};
use std::collections::HashSet;

pub const ASSEMBLY_PUSH_RECORD_STATUSES: [&str; 3] = [
    VIDEO_STATUS_COMPLETED,
    VIDEO_STATUS_RUNNING,
    VIDEO_STATUS_PENDING,
];

/// 从 generated_video.metadata_json 解析出的推送批次纯字段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssemblyPushMetadata {
    pub push_index: i32,
    pub status: String,
    pub source_video_ids: Vec<i64>,
}

/// 解析 assembly_push 对象上的 status。
fn assembly_push_metadata_status(
    video_id: i64,
    metadata: &Map<String, Value>,
) -> Result<String, String> {
    let status = metadata
        .get("status")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("推送批次 #{video_id} 缺少 assembly_push.status"))?;
    match status {
        ASSEMBLY_PUSH_STATUS_PENDING
        | ASSEMBLY_PUSH_STATUS_ACCEPTED
        | ASSEMBLY_PUSH_STATUS_REJECTED => Ok(status.to_string()),
        other => Err(format!(
            "推送批次 #{video_id} 的 assembly_push.status 无效: {other}"
        )),
    }
}

/// 从视频 metadata_json 解析 assembly_push 批次字段。
pub fn parse_assembly_push_metadata(
    video_id: i64,
    metadata_json: Option<&Value>,
) -> Result<AssemblyPushMetadata, String> {
    let metadata = metadata_json
        .and_then(|metadata| metadata.get("assembly_push"))
        .and_then(Value::as_object)
        .ok_or_else(|| format!("推送批次 #{video_id} 缺少 assembly_push metadata"))?;
    let push_index = metadata
        .get("push_index")
        .and_then(Value::as_i64)
        .and_then(|value| i32::try_from(value).ok())
        .filter(|value| *value > 0)
        .ok_or_else(|| format!("推送批次 #{video_id} 缺少有效 push_index"))?;
    let status = assembly_push_metadata_status(video_id, metadata)?;
    let values = metadata
        .get("source_video_ids")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("推送批次 #{video_id} 缺少 source_video_ids"))?;
    if values.is_empty() {
        return Err(format!("推送批次 #{video_id} 的 source_video_ids 不能为空"));
    }
    let mut seen = HashSet::new();
    let source_video_ids = values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let id = value.as_i64().filter(|id| *id > 0).ok_or_else(|| {
                format!("推送批次 #{video_id} 的 source_video_ids[{index}] 必须是正整数")
            })?;
            if !seen.insert(id) {
                return Err(format!(
                    "推送批次 #{video_id} 的 source_video_ids 包含重复 ID：{id}"
                ));
            }
            Ok(id)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(AssemblyPushMetadata {
        push_index,
        status,
        source_video_ids,
    })
}

/// 是否为仍锁定成片前缀的推送状态（非 rejected）。
pub fn is_active_assembly_push_status(status: &str) -> bool {
    status != ASSEMBLY_PUSH_STATUS_REJECTED
}
