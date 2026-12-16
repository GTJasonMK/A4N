use a4n_domain::{
    prompt_language::{PromptOutputLanguage, with_prompt_output_language_metadata},
    video_prompt::{
        ChapterVideoPromptRecordFields, ChapterVideoPromptSyncDraft,
        PROMPT_TYPE_FRAME_SEGMENT_PLAN, PROMPT_TYPE_VIDEO,
    },
};
use a4n_error::AppError;
use a4n_video_contract::{
    VideoExecutionUnitV2, VideoSegmentGuidanceModeV1, VideoSegmentPlanV2,
    chapter_generation::expected_contract_version,
};
use a4n_video_host_contract::{
    final_prompt::{FinalVideoPromptModelOutput, GenerateFinalVideoPromptInput},
    prompt_context::FinalPromptMode,
    prompt_output::{GeneratedVideoPromptShot, VideoFramePrompt},
};
use serde_json::{Value, json};

pub(super) struct FinalPromptDraft<'a> {
    pub(super) input: &'a GenerateFinalVideoPromptInput<'a>,
    pub(super) mode: FinalPromptMode,
    pub(super) language: PromptOutputLanguage,
    pub(super) unit: &'a VideoExecutionUnitV2,
    pub(super) segment: &'a VideoSegmentPlanV2,
    pub(super) frames: &'a [VideoFramePrompt],
    pub(super) assets: &'a Value,
    pub(super) asset_fingerprint: Value,
    pub(super) identity: Value,
    pub(super) model: FinalVideoPromptModelOutput,
}

pub(super) fn final_prompt_draft(
    input: FinalPromptDraft<'_>,
) -> Result<ChapterVideoPromptSyncDraft, AppError> {
    let FinalPromptDraft {
        input,
        mode,
        language,
        unit,
        segment,
        frames,
        assets,
        asset_fingerprint,
        identity,
        model,
    } = input;
    let recipe = &input.recipe;
    let shot = unit.unit_number;
    if model.prompt.shot_number() != shot
        || model.trace.workflow_run_id != Some(input.workflow_run_id)
    {
        return Err(AppError::InvalidArgument(
            "最终视频提示词结果与目标片段或工作流不一致".into(),
        ));
    }
    let workflow_mode = recipe.workflow_mode.as_str();
    let contract = expected_contract_version(workflow_mode, PROMPT_TYPE_VIDEO)
        .ok_or_else(|| AppError::InvalidArgument("最终视频提示词缺少保存合同".into()))?;
    let mut metadata = json!({
        "contract_version": contract,
        "video_unit": unit,
        "segment": segment,
        "available_assets": assets,
        "generation_asset_fingerprint": asset_fingerprint,
        "video_execution_identity": identity,
        "source_prompt_type": PROMPT_TYPE_FRAME_SEGMENT_PLAN,
        "source": input.source_metadata,
    });
    let (title, summary, visual, motion, negative, duration, aspect_ratio) =
        match (mode, model.prompt) {
            (FinalPromptMode::Chat, GeneratedVideoPromptShot::Chat(prompt)) => {
                metadata["chat_video"] = prompt.chat_video;
                metadata["generation_reference_image_ids"] = json!(segment.reference_image_ids);
                (
                    prompt.title,
                    prompt.scene_summary,
                    prompt.chat_prompt,
                    None,
                    prompt.negative_prompt,
                    prompt.duration_secs,
                    prompt.aspect_ratio,
                )
            }
            (mode, GeneratedVideoPromptShot::Api(prompt)) if mode != FinalPromptMode::Chat => {
                let fields = metadata
                    .as_object_mut()
                    .expect("metadata starts as an object");
                fields.extend(serde_json::Map::from_iter([
                    (
                        "shot".into(),
                        json!({
                            "shot_number": prompt.shot_number,
                            "title": prompt.title,
                            "scene_summary": prompt.scene_summary,
                            "self_contained_context": prompt.self_contained_context,
                            "start_state": prompt.start_state,
                            "end_state": prompt.end_state,
                            "transition_in": prompt.transition_in,
                        }),
                    ),
                    (
                        "self_contained_context".into(),
                        prompt.self_contained_context,
                    ),
                    ("start_state".into(), prompt.start_state),
                    ("end_state".into(), prompt.end_state),
                    ("transition_in".into(), prompt.transition_in),
                    ("blocking_plan".into(), prompt.blocking_plan),
                    ("lighting_plan".into(), prompt.lighting_plan),
                    ("emotion_action_beats".into(), prompt.emotion_action_beats),
                    ("dialogue_beats".into(), prompt.dialogue_beats),
                    ("cinematography_plan".into(), prompt.cinematography_plan),
                    ("temporal_beats".into(), prompt.temporal_beats),
                    ("reference_binding".into(), prompt.reference_binding),
                    ("continuity_check".into(), prompt.continuity_check),
                ]));
                let by_number = |number| frames.iter().find(|frame| frame.frame_number == number);
                match mode {
                    FinalPromptMode::Boundary => {
                        let (start, end) = unit
                            .start_frame_number
                            .zip(unit.end_frame_number)
                            .ok_or_else(|| {
                                AppError::InvalidArgument(format!(
                                    "视频提示词 #{shot} 对应视频单元缺少边界帧编号"
                                ))
                            })?;
                        let (first, last) = (by_number(start), by_number(end));
                        if segment.director_constraints.is_none()
                            && (first.is_none() || last.is_none())
                        {
                            return Err(AppError::InvalidArgument(format!(
                                "视频提示词 #{shot} 缺少对应边界帧"
                            )));
                        }
                        metadata["start_boundary_frame"] = json!(first);
                        metadata["end_boundary_frame"] = json!(last);
                    }
                    FinalPromptMode::FirstFrame => {
                        metadata["start_first_frame"] =
                            if recipe.guidance_mode == VideoSegmentGuidanceModeV1::SystemFrames {
                                json!(by_number(shot).ok_or_else(|| {
                                    AppError::InvalidArgument(format!(
                                        "视频提示词缺少片段 {shot} 的独立首帧提示词"
                                    ))
                                })?)
                            } else {
                                Value::Null
                            };
                    }
                    FinalPromptMode::Storyboard => {
                        metadata["storyboard_frame"] = json!(by_number(shot).ok_or_else(|| {
                            AppError::InvalidArgument(format!(
                                "分镜视频提示词 #{shot} 缺少对应分镜提示词"
                            ))
                        })?);
                        metadata["storyboard"] = json!({
                            "prompt_number": shot,
                            "image_id": prompt.reference_image_ids.first(),
                        });
                    }
                    FinalPromptMode::Chat => unreachable!("Chat output handled above"),
                }
                (
                    prompt.title,
                    prompt.scene_summary,
                    prompt.visual_prompt,
                    Some(prompt.motion_prompt),
                    prompt.negative_prompt,
                    prompt.duration_secs,
                    prompt.aspect_ratio,
                )
            }
            _ => {
                return Err(AppError::InvalidArgument(format!(
                    "{}输出类型不匹配",
                    mode.label()
                )));
            }
        };
    let negative = negative.trim();
    Ok(ChapterVideoPromptSyncDraft {
        fields: ChapterVideoPromptRecordFields {
            project_id: input.project_id,
            chapter_id: input.chapter_id,
            style: Some(recipe.style.clone()),
            prompt_type: PROMPT_TYPE_VIDEO.into(),
            workflow_mode: workflow_mode.into(),
            shot_number: shot,
            title: Some(title),
            scene_summary: Some(summary),
            visual_prompt: visual,
            motion_prompt: motion,
            negative_prompt: (!negative.is_empty()
                && !matches!(negative, "无" | "无特殊负面词" | "无特殊要求"))
            .then(|| negative.to_owned()),
            duration_secs: duration,
            aspect_ratio: Some(aspect_ratio),
            reference_image_ids_json: Some(json!(recipe.provider_reference_image_ids())),
            metadata_json: Some(with_prompt_output_language_metadata(metadata, language)),
        },
        generation_trace: Some(model.trace),
    })
}
