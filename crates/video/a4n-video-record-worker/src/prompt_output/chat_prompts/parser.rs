use a4n_domain::prompt_language::PromptOutputLanguage;
use a4n_error::AppError;
use std::collections::{HashMap, HashSet};

use crate::prompt_output::VideoSegmentPlan;
use crate::prompt_output::derived_fields::derive_chat_video;
use crate::prompt_output::validation::validate_reference_ids;
use crate::prompt_output::{
    derived_prompt_shot_number, ordered_segment_numbers, parse_strict_json_response,
};

use super::validation::{validate_chat_video_input_images, validate_chat_video_source_span_ids};
use a4n_video_contract::prompt_text::{required_text, validate_direct_prompt_text};
use a4n_video_host_contract::prompt_output::{
    ChatVideoPromptResponse, ChatVideoPromptShot, VideoPromptSource,
    validate_chat_video_prompt_text,
};

pub fn parse_chat_video_prompt_shots(
    raw: &str,
    segment_by_number: &HashMap<i32, &VideoSegmentPlan>,
    prompt_output_language: PromptOutputLanguage,
) -> Result<Vec<ChatVideoPromptShot>, AppError> {
    let response: ChatVideoPromptResponse = parse_strict_json_response(raw, "Chat 视频提示词")?;
    if response.shots.is_empty() {
        return Err(AppError::InvalidArgument(
            "Chat 视频提示词响应必须包含至少一个 shots 条目".to_string(),
        ));
    }

    let mut seen_numbers = HashSet::new();
    let ordered_segment_numbers = ordered_segment_numbers(segment_by_number);
    let shot_count = response.shots.len();
    let mut shots = Vec::with_capacity(response.shots.len());
    for (index, input) in response.shots.into_iter().enumerate() {
        let shot_number = derived_prompt_shot_number(
            index,
            shot_count,
            &ordered_segment_numbers,
            "Chat 视频提示词 shot_number",
        )?;
        let segment = segment_by_number.get(&shot_number).ok_or_else(|| {
            AppError::InvalidArgument(format!(
                "Chat 视频提示词 shot_number {} 必须对应已有片段编号",
                shot_number
            ))
        })?;
        let negative_prompt = input.negative_prompt.trim().to_string();
        validate_direct_prompt_text(&negative_prompt, "Chat 视频提示词 negative_prompt")?;
        let shot = ChatVideoPromptShot {
            shot_number,
            title: required_text(input.title, "Chat 视频提示词 title")?,
            scene_summary: required_text(input.scene_summary, "Chat 视频提示词 scene_summary")?,
            chat_prompt: required_text(input.chat_prompt, "Chat 视频提示词 chat_prompt")?,
            negative_prompt,
            chat_video: derive_chat_video(segment),
            duration_secs: segment.duration_secs,
            aspect_ratio: segment.aspect_ratio.clone(),
            reference_image_ids: segment.reference_image_ids.clone(),
        };
        let shot = validate_chat_video_prompt_shot_against_segment(
            shot,
            &(*segment).into(),
            prompt_output_language,
        )
        .map_err(|err| match err {
            AppError::InvalidArgument(message) => AppError::InvalidArgument(format!(
                "Chat 视频提示词 shot_number {} 无效：{}",
                shot_number, message
            )),
            other => other,
        })?;
        if !seen_numbers.insert(shot.shot_number) {
            return Err(AppError::InvalidArgument(format!(
                "Chat 视频提示词 shot_number {} 重复",
                shot.shot_number
            )));
        }
        shots.push(shot);
    }
    Ok(shots)
}

pub fn validate_chat_video_prompt_shot_against_segment(
    shot: ChatVideoPromptShot,
    source: &VideoPromptSource<'_>,
    prompt_output_language: PromptOutputLanguage,
) -> Result<ChatVideoPromptShot, AppError> {
    validate_chat_video_prompt_text(&shot.chat_prompt, prompt_output_language)?;
    validate_reference_ids(
        &shot.reference_image_ids,
        "Chat 视频提示词 reference_image_ids",
    )?;
    validate_chat_video_source_span_ids(&shot.chat_video, source)?;
    validate_chat_video_input_images(&shot.chat_video, &shot.reference_image_ids)?;
    Ok(shot)
}
