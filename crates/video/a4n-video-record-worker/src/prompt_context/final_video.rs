use a4n_domain::prompt_language::PromptOutputLanguage;
use a4n_error::AppError;
use a4n_video_host_contract::prompt_context::{FinalPromptMaterials, FinalPromptMode};
use serde_json::{Map, Value, json};

use super::frame_context::{
    add_input_frame_usage_constraint, focused_segment_plan, lightweight_chapter_context,
    storyboard_frame_for_segment, video_prompt_input_frames,
};
use super::public_context::final_video_prompt_public_context;
use super::references::reference_asset_summaries;
use super::rules::{
    final_video_prompt_output_contract, insert_rule_value, rule_text,
    video_prompt_common_constraints, video_prompt_task,
};
use super::{VideoPromptCommonConstraintInput, VideoPromptContractMode};

pub(super) fn final_video(
    rules: &Map<String, Value>,
    input: &FinalPromptMaterials<'_>,
    mode: FinalPromptMode,
) -> Result<(String, Value), AppError> {
    let common = &input.common;
    let language = PromptOutputLanguage::from_code(&common.prompt_output_language)?;
    let (frames_key, frames) = match mode {
        FinalPromptMode::Storyboard => (
            "storyboard_frame",
            storyboard_frame_for_segment(&input.frame_prompts, &input.current_segment)?,
        ),
        _ => (
            "input_frames",
            video_prompt_input_frames(&input.frame_prompts, &input.current_segment)?,
        ),
    };
    let mut constraints = video_prompt_common_constraints(VideoPromptCommonConstraintInput {
        rules,
        mode: match mode {
            FinalPromptMode::Chat => VideoPromptContractMode::Chat,
            _ => VideoPromptContractMode::Api,
        },
        style: &common.style,
        prompt_output_language: language,
        duration_secs: input.duration_secs,
        aspect_ratio: &common.aspect_ratio,
        reference_ids: &common.reference_ids,
    })?;
    if !matches!(mode, FinalPromptMode::Storyboard) {
        add_input_frame_usage_constraint(
            &mut constraints,
            &frames,
            input.previous_completed_shot.as_deref(),
            language,
        );
    }
    let prompt_name = mode.prompt_name();
    let mode_rules: &[(&str, &str)] = match mode {
        FinalPromptMode::Boundary => &[("continuity_rule", "boundary_continuity_rule_draft")],
        FinalPromptMode::FirstFrame => &[(
            "serial_continuity_rule",
            "first_frame_serial_continuity_rule_draft",
        )],
        FinalPromptMode::Chat => &[
            ("chat_prompt_scope", "chat_prompt_scope_rule"),
            ("input_image_rule", "chat_input_image_rule_draft"),
            ("director_rule", "chat_director_rule"),
            ("continuity_rule", "chat_continuity_rule_draft"),
        ],
        FinalPromptMode::Storyboard => &[
            ("storyboard_usage_rule", "storyboard_video_usage_rule"),
            ("continuity_rule", "storyboard_video_continuity_rule_draft"),
        ],
    };
    for (key, rule) in mode_rules {
        insert_rule_value(&mut constraints, key, rules, rule)?;
    }
    let task = video_prompt_task(
        rules,
        prompt_name,
        &format!("task_instruction_{prompt_name}"),
    )?;
    let instruction = rule_text(rules, &format!("user_instruction_{prompt_name}"))?;
    let reference_asset_summaries = reference_asset_summaries(&common.available_assets)?;
    let focused_segment_plan = focused_segment_plan(&common.segment_plan, &input.current_segment)?;
    let output_contract = match mode {
        FinalPromptMode::Chat => json!({
            "format": "json_object",
            "prompt_name": prompt_name,
            "required_root_field": "shots",
            "required_shot_count": 1,
            "required_shot_fields": ["title", "scene_summary", "chat_prompt", "negative_prompt"]
        }),
        _ => final_video_prompt_output_contract(prompt_name),
    };
    let payload = json!({
        "task": task,
        "chapter": lightweight_chapter_context(common.chapter_summary.as_deref(), common.chapter_analysis.as_deref()),
        "previous_steps": {
            "focused_chapter_video_segment_plan": focused_segment_plan,
            "previous_completed_shot": input.previous_completed_shot
        },
        "current_segment": input.current_segment,
        "reference_asset_summaries": reference_asset_summaries,
        (frames_key): frames,
        "constraints": constraints,
        "output_contract": output_contract
    });
    Ok((instruction, final_video_prompt_public_context(&payload)))
}
