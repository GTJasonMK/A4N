#[cfg(test)]
use a4n_domain::prompt_language::PromptOutputLanguage;
use a4n_error::AppError;
use a4n_video_host_contract::prompt_output as contracts;
use serde_json::Value;

pub(crate) fn output_schema(prompt_name: &str) -> Result<Value, AppError> {
    use a4n_domain::json_contract::typed_output_schema;
    Ok(match prompt_name {
        "chapter_video_segment_plan" => {
            typed_output_schema::<a4n_video_contract::VideoSegmentPlanResponse>()
        }
        "chapter_video_frame_prompts" | "chapter_video_first_frame_prompts" => {
            typed_output_schema::<contracts::StaticVideoFramePromptResponse>()
        }
        "chapter_video_storyboard_prompts" => {
            typed_output_schema::<contracts::StoryboardVideoFramePromptResponse>()
        }
        "chapter_video_chat_prompt" => typed_output_schema::<contracts::ChatVideoPromptResponse>(),
        "chapter_video_inserted_segment" => {
            typed_output_schema::<a4n_video_contract::prompt_text::InsertedSegmentDraft>()
        }
        "chapter_video_prompt"
        | "chapter_video_first_frame_video_prompt"
        | "chapter_video_storyboard_video_prompt" => {
            typed_output_schema::<contracts::VideoPromptResponse>()
        }
        _ => {
            return Err(AppError::InvalidArgument(format!(
                "未知视频文本输出合同：{prompt_name}"
            )));
        }
    })
}

#[cfg(test)]
#[test]
fn model_contract_matrix() {
    for name in [
        "chapter_video_segment_plan",
        "chapter_video_frame_prompts",
        "chapter_video_first_frame_prompts",
        "chapter_video_storyboard_prompts",
        "chapter_video_chat_prompt",
        "chapter_video_inserted_segment",
        "chapter_video_prompt",
        "chapter_video_first_frame_video_prompt",
        "chapter_video_storyboard_video_prompt",
    ] {
        a4n_test_support::model_contract::emit_schema(name, output_schema(name).unwrap());
    }
}

#[cfg(test)]
pub(in crate::video) use a4n_video_contract::prompt_text::validate_reference_label_text;
#[cfg(test)]
pub(in crate::video) use a4n_video_contract::{
    VideoExecutionProjectionV3 as VideoShootingScriptProjection,
    VideoSegmentPlanV2 as VideoSegmentPlan,
};
#[cfg(test)]
pub(in crate::video) use a4n_video_record_worker::prompt_output::{
    parse_chat_video_prompt_shots, parse_storyboard_frame_prompts_with_defaults,
    parse_video_frame_prompts_with_defaults, parse_video_prompt_shots,
    validate_video_prompt_shot_against_segment,
};
#[cfg(test)]
pub(in crate::video) use contracts::{ChatVideoPromptShot, VideoPromptShot};
#[cfg(test)]
pub(in crate::video) use contracts::{VideoFramePrompt, VideoFramePromptDefaults};

#[cfg(test)]
mod tests;
