use a4n_error::AppError;
use a4n_video_contract::VideoSegmentExecutionRecipeV1;
use a4n_video_host_contract::segment_plan::video_segment_plan_execution_identity;
use serde_json::{Value, json};

use a4n_llm_context::LlmContextManifest;

use super::super::{VideoSegmentPlan, VideoShootingScriptProjection};

pub(in crate::video::prompts::generation::frame_prompts) fn serialize_video_value<
    T: serde::Serialize,
>(
    value: &T,
    context: &str,
) -> Result<Value, AppError> {
    serde_json::to_value(value)
        .map_err(|err| AppError::InvalidArgument(format!("{context} 序列化失败: {err}")))
}

pub(in crate::video::prompts::generation::frame_prompts) fn video_stage_fingerprint(
    prompt_name: &str,
    context_manifest: &LlmContextManifest,
    extra: Value,
) -> Value {
    json!({
        "schema_version": 1,
        "prompt_name": prompt_name,
        "context_manifest": context_manifest,
        "extra": extra,
    })
}

pub(crate) fn video_execution_chain_identity(
    projection: &VideoShootingScriptProjection,
    segment_plan: &[VideoSegmentPlan],
    style: &str,
    duration_secs: i32,
    aspect_ratio: &str,
) -> Result<Value, AppError> {
    video_segment_plan_execution_identity(
        &projection.shooting_script_identity,
        segment_plan,
        style,
        duration_secs,
        aspect_ratio,
    )
    .map_err(AppError::InvalidArgument)
}

pub(in crate::video) fn video_segment_execution_identity(
    identity: Value,
    segment_plan_prompt_id: Option<i64>,
    recipe: Option<&VideoSegmentExecutionRecipeV1>,
    target: (&str, i32),
) -> Result<Value, AppError> {
    a4n_video_contract::video_segment_execution_identity(
        identity,
        segment_plan_prompt_id.ok_or_else(|| {
            AppError::InvalidArgument("片段执行缺少 segment_plan_prompt_id".to_string())
        })?,
        recipe
            .ok_or_else(|| AppError::InvalidArgument("片段执行缺少 segment_recipe".to_string()))?,
        target,
    )
    .map_err(AppError::InvalidArgument)
}
