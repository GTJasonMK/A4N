use std::{borrow::Cow, collections::HashMap};

use a4n_domain::{prompt_language::PromptOutputLanguage, video_prompt::ChapterVideoPromptRecord};
use a4n_error::AppError;
use a4n_video_contract::VideoSegmentPlanV2;
use a4n_video_host_contract::{
    prompt_context::FinalPromptMode,
    prompt_output::{
        ChatVideoPromptShot, FinalVideoPromptKind, GeneratedVideoPromptShot,
        ValidateVideoPromptOutputInput, VideoPromptOutputValidation, VideoPromptShot,
    },
};

use self::metadata::{
    SavedChatVideoPromptMetadata, SavedVideoPromptMetadata, required_row_aspect_ratio,
    required_row_text, row_metadata, row_reference_image_ids,
};

mod metadata;

pub(super) fn validate_saved_prompt(
    row: &ChapterVideoPromptRecord,
    mode: FinalPromptMode,
    language: PromptOutputLanguage,
    segment: &VideoSegmentPlanV2,
) -> Result<(), AppError> {
    let shot_number = row.shot_number;
    let label = mode.label();
    let title = required_row_text(&row.title, row, label, "title")?;
    let scene_summary = required_row_text(&row.scene_summary, row, label, "scene_summary")?;
    let duration_secs = row.duration_secs;
    let aspect_ratio = required_row_aspect_ratio(row, label)?;
    let reference_image_ids = row_reference_image_ids(row, label)?;
    let negative_prompt = row.negative_prompt.clone().unwrap_or_default();
    let (kind, prompt) = if mode == FinalPromptMode::Chat {
        let metadata = row_metadata::<SavedChatVideoPromptMetadata>(row, label)?;
        (
            FinalVideoPromptKind::Chat,
            GeneratedVideoPromptShot::Chat(ChatVideoPromptShot {
                shot_number,
                title,
                scene_summary,
                chat_prompt: row.visual_prompt.clone(),
                negative_prompt,
                chat_video: metadata.chat_video,
                duration_secs,
                aspect_ratio,
                reference_image_ids,
            }),
        )
    } else {
        let metadata = row_metadata::<SavedVideoPromptMetadata>(row, label)?;
        let motion_prompt = row.motion_prompt.clone().ok_or_else(|| {
            AppError::InvalidArgument(format!("已保存{label} #{shot_number} 缺少 motion_prompt"))
        })?;
        (
            FinalVideoPromptKind::Api,
            GeneratedVideoPromptShot::Api(Box::new(VideoPromptShot {
                shot_number,
                title,
                scene_summary,
                visual_prompt: row.visual_prompt.clone(),
                motion_prompt,
                negative_prompt,
                self_contained_context: metadata.self_contained_context,
                start_state: metadata.start_state,
                end_state: metadata.end_state,
                transition_in: metadata.transition_in,
                blocking_plan: metadata.blocking_plan,
                lighting_plan: metadata.lighting_plan,
                emotion_action_beats: metadata.emotion_action_beats,
                dialogue_beats: metadata.dialogue_beats,
                cinematography_plan: metadata.cinematography_plan,
                temporal_beats: metadata.temporal_beats,
                reference_binding: metadata.reference_binding,
                continuity_check: metadata.continuity_check,
                duration_secs,
                aspect_ratio,
                reference_image_ids,
            })),
        )
    };
    crate::prompt_output::validate_video_prompt_output(ValidateVideoPromptOutputInput {
        project_id: row.project_id,
        prompt_output_language: language.as_str().into(),
        validation: VideoPromptOutputValidation::SavedVideos {
            kind,
            prompts: vec![Cow::Owned(prompt)],
            sources: HashMap::from([(shot_number, segment.into())]),
            label: label.into(),
        },
    })?;
    Ok(())
}
