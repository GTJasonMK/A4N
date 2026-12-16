use a4n_domain::video_prompt::ChapterVideoPromptRecord;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

use super::boundary_frame_numbers_for_prompt;
use crate::{
    VIDEO_EXECUTION_CONTRACT_EPOCH, VideoSegmentExecutionRecipeV1, VideoSegmentGuidanceModeV1,
};

/// 应用内视频 provider 支持的工作流。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProviderGenerationWorkflow {
    BoundaryFrames,
    FirstFrameChain,
    Storyboard,
    Keyframes,
    TextOnly,
}

impl ProviderGenerationWorkflow {
    pub fn uses_first_frame_chain(self) -> bool {
        matches!(self, Self::FirstFrameChain)
    }

    pub fn uses_storyboard(self) -> bool {
        matches!(self, Self::Storyboard)
    }

    pub fn uses_keyframes(self) -> bool {
        matches!(self, Self::Keyframes)
    }

    pub fn uses_text_only(self) -> bool {
        matches!(self, Self::TextOnly)
    }
}

/// 校验并返回提示词来源类型。
pub fn required_prompt_source_prompt_type(
    prompt_id: i64,
    metadata_json: Option<&Value>,
) -> Result<&str, String> {
    metadata_json
        .and_then(|metadata| metadata.get("source_prompt_type"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("视频提示词 #{prompt_id} 缺少 source_prompt_type"))
}

pub fn ensure_provider_generation_workflow(
    prompt: &ChapterVideoPromptRecord,
) -> Result<(), String> {
    match prompt.workflow_mode.as_str() {
        a4n_domain::video_workflow::WORKFLOW_MODE_BOUNDARY_FRAMES
        | a4n_domain::video_workflow::WORKFLOW_MODE_FIRST_FRAME_CHAIN
        | a4n_domain::video_workflow::WORKFLOW_MODE_STORYBOARD => Ok(()),
        a4n_domain::video_workflow::WORKFLOW_MODE_CHAT_VIDEO => Err(format!(
            "视频提示词 #{} 属于 Chat 生视频模式，不使用应用内视频 provider 生成；请复制提示词到外部 Chat 工具生成后导入视频",
            prompt.id
        )),
        other => Err(format!(
            "视频提示词 #{} workflow_mode 无效: {}",
            prompt.id, other
        )),
    }
}

pub fn prompt_provider_workflow_for_recipe(
    prompt: &ChapterVideoPromptRecord,
    recipe: &VideoSegmentExecutionRecipeV1,
) -> Result<ProviderGenerationWorkflow, String> {
    ensure_provider_generation_workflow(prompt)?;
    provider_generation_workflow_for_guidance(
        prompt.id,
        &prompt.workflow_mode,
        recipe.guidance_mode,
    )
}

fn provider_generation_workflow_for_guidance(
    prompt_id: i64,
    workflow_mode: &str,
    guidance_mode: VideoSegmentGuidanceModeV1,
) -> Result<ProviderGenerationWorkflow, String> {
    match guidance_mode {
        VideoSegmentGuidanceModeV1::None => Ok(ProviderGenerationWorkflow::TextOnly),
        VideoSegmentGuidanceModeV1::Keyframes => Ok(ProviderGenerationWorkflow::Keyframes),
        VideoSegmentGuidanceModeV1::Continuity
            if workflow_mode != a4n_domain::video_workflow::WORKFLOW_MODE_FIRST_FRAME_CHAIN =>
        {
            Err(format!(
                "视频提示词 #{prompt_id} 只有首帧续接方案可以使用 continuity 引导"
            ))
        }
        VideoSegmentGuidanceModeV1::Continuity => Ok(ProviderGenerationWorkflow::FirstFrameChain),
        VideoSegmentGuidanceModeV1::SystemFrames => match workflow_mode {
            a4n_domain::video_workflow::WORKFLOW_MODE_BOUNDARY_FRAMES => {
                Ok(ProviderGenerationWorkflow::BoundaryFrames)
            }
            a4n_domain::video_workflow::WORKFLOW_MODE_FIRST_FRAME_CHAIN => {
                Ok(ProviderGenerationWorkflow::FirstFrameChain)
            }
            a4n_domain::video_workflow::WORKFLOW_MODE_STORYBOARD => {
                Ok(ProviderGenerationWorkflow::Storyboard)
            }
            other => Err(format!(
                "视频提示词 #{prompt_id} workflow_mode 无效: {other}"
            )),
        },
    }
}

pub fn first_frame_chain_missing_start_image_message(
    prompt: &ChapterVideoPromptRecord,
    guidance_mode: VideoSegmentGuidanceModeV1,
) -> String {
    if guidance_mode == VideoSegmentGuidanceModeV1::SystemFrames {
        format!(
            "片段 {} 缺少独立首帧图片，请先生成当前片段首帧提示词对应的图片",
            prompt.shot_number
        )
    } else {
        format!(
            "片段 {} 缺少所选续接来源视频的尾帧图片，请检查来源视频是否已完成并采集尾帧",
            prompt.shot_number,
        )
    }
}

pub fn boundary_frame_missing_image_message(
    prompt: &ChapterVideoPromptRecord,
    has_first_frame: bool,
    has_last_frame: bool,
) -> Option<String> {
    let (first_frame_number, last_frame_number) = match boundary_frame_numbers_for_prompt(prompt) {
        Ok(numbers) => numbers,
        Err(message) => return Some(message),
    };
    let mut missing = Vec::new();
    if !has_first_frame {
        missing.push(format!("第 {first_frame_number} 张首帧边界图"));
    }
    if !has_last_frame {
        missing.push(format!("第 {last_frame_number} 张尾帧边界图"));
    }
    if missing.is_empty() {
        return None;
    }
    Some(format!(
        "首尾帧模式第 {} 个视频单元缺少{}，请在当前片段配置中点击首帧或尾帧槽位生成对应边界帧图片",
        prompt.shot_number,
        missing.join("、")
    ))
}

pub fn storyboard_missing_image_message(prompt: &ChapterVideoPromptRecord) -> String {
    format!(
        "分镜模式第 {} 个视频单元缺少分镜图，请先生成分镜提示词对应的分镜图片",
        prompt.shot_number
    )
}

/// 校验并返回 `video_execution_identity` 对象拷贝。
pub fn required_video_execution_identity(
    prompt_id: i64,
    metadata_json: Option<&Value>,
) -> Result<Value, String> {
    let metadata = metadata_json.ok_or_else(|| {
        format!("视频提示词 #{prompt_id} 缺少 metadata_json，无法验证视频执行身份")
    })?;
    let identity = metadata
        .get("video_execution_identity")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            format!(
                "视频提示词 #{prompt_id} 缺少 metadata_json.video_execution_identity，请重新生成视频提示词"
            )
        })?;
    if identity.get("contract_epoch").and_then(Value::as_u64)
        != Some(VIDEO_EXECUTION_CONTRACT_EPOCH as u64)
    {
        return Err(format!(
            "视频提示词 #{prompt_id} 的 video_execution_identity.contract_epoch 不是当前合同 {}",
            VIDEO_EXECUTION_CONTRACT_EPOCH
        ));
    }
    for key in [
        "frame_set_sha256",
        "source_content_sha256",
        "style_sha256",
        "aspect_ratio",
        "prompt_output_language",
        "source_shot_id",
        "segment_sha256",
        "segment_recipe_fingerprint",
    ] {
        if identity
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .is_none_or(str::is_empty)
        {
            return Err(format!(
                "视频提示词 #{prompt_id} 的 video_execution_identity.{key} 缺少有效字符串"
            ));
        }
    }
    if identity
        .get("duration_secs")
        .and_then(Value::as_i64)
        .is_none_or(|value| value <= 0)
    {
        return Err(format!(
            "视频提示词 #{prompt_id} 的 video_execution_identity.duration_secs 必须是正整数"
        ));
    }
    for key in ["segment_plan_prompt_id", "segment_index_in_shot"] {
        if identity
            .get(key)
            .and_then(Value::as_i64)
            .is_none_or(|value| value <= 0)
        {
            return Err(format!(
                "视频提示词 #{prompt_id} 的 video_execution_identity.{key} 必须是正整数"
            ));
        }
    }
    for key in ["shooting_script_identity", "generation_asset_fingerprint"] {
        if !identity.get(key).is_some_and(Value::is_object) {
            return Err(format!(
                "视频提示词 #{prompt_id} 的 video_execution_identity.{key} 必须是 JSON 对象"
            ));
        }
    }
    Ok(Value::Object(identity.clone()))
}

/// 合并分镜图与提示词参考图 ID（去重、忽略 ≤0）。
pub fn reference_ids_with_storyboard_image(
    storyboard_image_id: Option<i64>,
    prompt_reference_ids: &[i64],
) -> Vec<i64> {
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    for id in storyboard_image_id
        .into_iter()
        .chain(prompt_reference_ids.iter().copied())
    {
        if id > 0 && seen.insert(id) {
            ids.push(id);
        }
    }
    ids
}
