use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

use a4n_domain::{llm::parse_strict_json_response, prompt_language::PromptOutputLanguage};
use a4n_error::AppError;
use a4n_video_contract::{
    VideoSegmentPlanV2 as VideoSegmentPlan, prompt_text::VIDEO_PROMPT_DIALOGUE_BEAT_FIELDS,
};
use a4n_video_host_contract::prompt_output as contracts;
use contracts::{
    FinalVideoPromptKind, FramePromptOutputKind, GeneratedVideoPromptShot,
    ValidateVideoPromptOutputInput, VideoFramePrompt, VideoFramePromptDefaults,
    VideoPromptOutputValidation, VideoPromptShot, VideoPromptSource,
    ensure_video_reference_ids_known, validate_boundary_frame_image_binding,
    validate_storyboard_frame,
};
use serde_json::Value;

mod chat_prompts;
mod derived_fields;
mod frame_parser;
mod shot_parser;
mod style;
mod validation;

pub use chat_prompts::parse_chat_video_prompt_shots;
pub use derived_fields::video_prompt_shot_from_input;
pub use frame_parser::{
    parse_storyboard_frame_prompts_with_defaults, parse_video_frame_prompts_with_defaults,
};
pub use shot_parser::parse_video_prompt_shots;
pub use style::frame_prompt_with_style_template;
pub use validation::validate_shot as validate_video_prompt_shot_against_segment;

use chat_prompts::validate_chat_video_prompt_shot_against_segment;
use shot_parser::{derived_prompt_shot_number, ordered_segment_numbers};
use validation::{
    validate_frame_prompt, validate_model_shot as validate_model_video_prompt_shot_against_segment,
};

pub fn validate_video_prompt_output(
    input: ValidateVideoPromptOutputInput<'_>,
) -> Result<Value, AppError> {
    let language = PromptOutputLanguage::from_code(&input.prompt_output_language)
        .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
    match input.validation {
        VideoPromptOutputValidation::Frame {
            kind,
            output,
            defaults,
            allowed_reference_ids,
        } => {
            let frame = validate_generated_frame(
                kind,
                &output,
                defaults,
                &allowed_reference_ids,
                language,
            )?;
            serde_json::to_value(frame).map_err(AppError::Serialization)
        }
        VideoPromptOutputValidation::GeneratedVideo {
            kind,
            output,
            shot_number,
            segment,
            allowed_reference_ids,
            label,
        } => {
            let segments = HashMap::from([(shot_number, segment.as_ref())]);
            let prompt = match kind {
                FinalVideoPromptKind::Api => {
                    let prompts = parse_video_prompt_shots(&output, &segments, language)?;
                    GeneratedVideoPromptShot::Api(Box::new(take_single_shot(prompts, &label)?))
                }
                FinalVideoPromptKind::Chat => {
                    let prompts = parse_chat_video_prompt_shots(&output, &segments, language)?;
                    let prompt = take_single_shot(prompts, &label)?;
                    ensure_video_reference_ids_known(
                        &prompt.reference_image_ids,
                        &allowed_reference_ids,
                        &format!("{label} #{}", prompt.shot_number),
                    )?;
                    GeneratedVideoPromptShot::Chat(prompt)
                }
            };
            serde_json::to_value(prompt).map_err(AppError::Serialization)
        }
        VideoPromptOutputValidation::SavedVideos {
            kind,
            prompts,
            sources,
            label,
        } => {
            validate_saved_videos(kind, prompts, &sources, language, &label)?;
            Ok(Value::Null)
        }
    }
}

fn validate_generated_frame(
    kind: FramePromptOutputKind<'_>,
    output: &str,
    defaults: VideoFramePromptDefaults<'_>,
    allowed_reference_ids: &HashSet<i64>,
    language: PromptOutputLanguage,
) -> Result<VideoFramePrompt, AppError> {
    let defaults = [defaults];
    let frames = match kind {
        FramePromptOutputKind::FirstFrame | FramePromptOutputKind::Boundary { .. } => {
            parse_video_frame_prompts_with_defaults(output, &defaults, language)?
        }
        FramePromptOutputKind::Storyboard { .. } => {
            parse_storyboard_frame_prompts_with_defaults(output, &defaults, language)?
        }
    };
    let [mut frame] = <[_; 1]>::try_from(frames).map_err(|frames: Vec<_>| {
        AppError::InvalidArgument(format!(
            "当前帧提示词输出必须只有一条，实际返回 {} 条",
            frames.len()
        ))
    })?;
    match kind {
        FramePromptOutputKind::FirstFrame => {
            ensure_video_reference_ids_known(
                &frame.reference_image_ids,
                allowed_reference_ids,
                "初始首帧",
            )?;
        }
        FramePromptOutputKind::Boundary {
            style,
            required_aspect_ratios,
            previous_frame_image_id,
        } => {
            validate_frame_aspect_ratios(
                &frame,
                "边界帧",
                required_aspect_ratios.iter().map(Cow::as_ref),
            )?;
            frame.frame_prompt =
                frame_prompt_with_style_template(&frame.frame_prompt, &style, language);
            validate_boundary_frame_image_binding(
                &frame,
                allowed_reference_ids,
                previous_frame_image_id,
            )?;
        }
        FramePromptOutputKind::Storyboard {
            style,
            required_aspect_ratio,
        } => {
            frame.frame_prompt =
                frame_prompt_with_style_template(&frame.frame_prompt, &style, language);
            validate_storyboard_frame(
                &frame,
                &required_aspect_ratio,
                &defaults[0].segment_numbers,
                allowed_reference_ids,
            )?;
        }
    }
    Ok(frame)
}

fn validate_frame_aspect_ratios<'a>(
    frame: &VideoFramePrompt,
    label: &str,
    required_aspect_ratios: impl IntoIterator<Item = &'a str>,
) -> Result<(), AppError> {
    for expected in required_aspect_ratios {
        if frame.aspect_ratio != expected {
            return Err(AppError::InvalidArgument(format!(
                "{label} #{} aspect_ratio 必须为 {expected}，实际为 {}",
                frame.frame_number, frame.aspect_ratio
            )));
        }
    }
    Ok(())
}

fn take_single_shot<T>(prompts: Vec<T>, label: &str) -> Result<T, AppError> {
    let [prompt] = <[_; 1]>::try_from(prompts).map_err(|prompts: Vec<_>| {
        AppError::InvalidArgument(format!(
            "{label} 必须只返回当前片段 1 条 shot，实际返回 {} 条",
            prompts.len()
        ))
    })?;
    Ok(prompt)
}

fn validate_saved_videos(
    kind: FinalVideoPromptKind,
    prompts: Vec<Cow<'_, GeneratedVideoPromptShot>>,
    sources: &HashMap<i32, VideoPromptSource<'_>>,
    language: PromptOutputLanguage,
    label: &str,
) -> Result<(), AppError> {
    let description = match kind {
        FinalVideoPromptKind::Api => "视频提示词",
        FinalVideoPromptKind::Chat => "Chat 视频提示词",
    };
    let mut seen = HashSet::new();
    for prompt in prompts {
        let shot_number = prompt.shot_number();
        let source = sources.get(&shot_number).ok_or_else(|| {
            AppError::InvalidArgument(format!(
                "{description} shot_number {shot_number} 必须对应已有片段编号"
            ))
        })?;
        let checked = match (kind, prompt.into_owned()) {
            (FinalVideoPromptKind::Api, GeneratedVideoPromptShot::Api(prompt)) => {
                validate_video_prompt_shot_against_segment(*prompt, source, language).map(drop)
            }
            (FinalVideoPromptKind::Chat, GeneratedVideoPromptShot::Chat(prompt)) => {
                validate_chat_video_prompt_shot_against_segment(prompt, source, language).map(drop)
            }
            (FinalVideoPromptKind::Chat, GeneratedVideoPromptShot::Api(_)) => {
                return Err(AppError::InvalidArgument(format!(
                    "{label}链路收到 API 视频提示词 #{shot_number}，输出类型不匹配"
                )));
            }
            (FinalVideoPromptKind::Api, GeneratedVideoPromptShot::Chat(_)) => {
                return Err(AppError::InvalidArgument(format!(
                    "{label}链路收到 Chat 视频提示词 #{shot_number}，输出类型不匹配"
                )));
            }
        };
        checked.map_err(|error| match error {
            AppError::InvalidArgument(message) => AppError::InvalidArgument(format!(
                "{description} shot_number {shot_number} 无效：{message}"
            )),
            other => other,
        })?;
        if !seen.insert(shot_number) {
            return Err(AppError::InvalidArgument(format!(
                "{description} shot_number {shot_number} 重复"
            )));
        }
    }
    Ok(())
}
