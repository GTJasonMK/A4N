use std::collections::{BTreeMap, HashMap, HashSet};

use a4n_db::DatabaseConnection;
use a4n_domain::{
    image::{
        IMAGE_GENERATION_SOURCE_VIDEO_FIRST_FRAME_PROMPT,
        IMAGE_GENERATION_SOURCE_VIDEO_STORYBOARD_PROMPT, image_generation_prompt_id,
        image_generation_source,
    },
    prompt_language::{PromptOutputLanguage, metadata_matches_prompt_output_language},
    video_prompt::{ChapterVideoPromptRecord, PROMPT_TYPE_FRAME_SEGMENT_PLAN},
};
use a4n_error::AppError;
use a4n_video_contract::{
    VideoExecutionUnitV2, VideoSegmentGuidanceModeV1, prompt_text::validate_reference_label_text,
};
use a4n_video_host_contract::{
    final_prompt::GenerateFinalVideoPromptInput,
    prompt_context::{
        FinalPromptMode, available_video_image_ids, boundary_frame_image_ids,
        frame_prompt_row_matches_video_input_contract,
    },
    prompt_output::{
        VideoFramePrompt, ensure_video_reference_ids_known, saved_frame_prompt,
        validate_storyboard_frame,
    },
};
use serde_json::Value;

pub(super) struct FinalPromptFrames {
    pub(super) frames: Vec<VideoFramePrompt>,
    pub(super) reference_ids: Vec<i64>,
}

pub(super) async fn select_frames(
    db: &DatabaseConnection,
    input: &GenerateFinalVideoPromptInput<'_>,
    unit: &VideoExecutionUnitV2,
    mode: FinalPromptMode,
    language: PromptOutputLanguage,
    frame_identity: &Value,
    available_assets: &Value,
) -> Result<FinalPromptFrames, AppError> {
    let system_frames = input.recipe.guidance_mode == VideoSegmentGuidanceModeV1::SystemFrames;
    if mode == FinalPromptMode::Chat
        || (!system_frames
            && mode != FinalPromptMode::Storyboard
            && (mode == FinalPromptMode::FirstFrame
                || unit.prompt_segment.director_constraints.is_some()))
    {
        return Ok(FinalPromptFrames {
            frames: Vec::new(),
            reference_ids: input.recipe.reference_image_ids.clone(),
        });
    }
    let kind = mode.frame_kind();
    let expected = kind.frame_numbers(unit.unit_number);
    let rows = a4n_db::video::read_models::chapter_video_prompt_workflow_records(
        db,
        input.project_id,
        input.chapter_id,
        kind.prompt_type(),
        kind.workflow_mode(),
        true,
    )
    .await?;
    let mut by_number: BTreeMap<i32, ChapterVideoPromptRecord> = BTreeMap::new();
    for row in rows {
        if !expected.contains(&row.shot_number)
            || !frame_prompt_row_matches_video_input_contract(
                &row,
                kind.workflow_mode(),
                kind.prompt_type(),
                PROMPT_TYPE_FRAME_SEGMENT_PLAN,
                frame_identity,
            )
        {
            continue;
        }
        let matches_language = |row: &ChapterVideoPromptRecord| {
            metadata_matches_prompt_output_language(row.metadata_json.as_ref(), language)
        };
        match by_number.entry(row.shot_number) {
            std::collections::btree_map::Entry::Occupied(mut entry)
                if matches_language(&row) && !matches_language(entry.get()) =>
            {
                entry.insert(row);
            }
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(row);
            }
            _ => {}
        }
    }
    let rows = by_number.values().collect::<Vec<_>>();
    let count = expected.clone().count();
    let (key, label) = match mode {
        FinalPromptMode::Boundary => ("boundary_frame", "边界帧提示词"),
        FinalPromptMode::FirstFrame => ("first_frame", "首帧提示词"),
        FinalPromptMode::Storyboard => ("storyboard_frame", "分镜提示词"),
        FinalPromptMode::Chat => unreachable!("Chat uses no system frames"),
    };
    let mut image_ids = HashMap::new();
    if system_frames && !rows.is_empty() {
        let projects = a4n_db::video::video_asset_project_ids_record(db, input.project_id).await?;
        let images = a4n_db::video::read_models::generated_images_for_projects_chapter_by_id_desc(
            db,
            &projects,
            input.chapter_id,
        )
        .await?;
        if mode == FinalPromptMode::Boundary {
            image_ids = boundary_frame_image_ids(&rows, images);
        } else {
            let source = if mode == FinalPromptMode::Storyboard {
                IMAGE_GENERATION_SOURCE_VIDEO_STORYBOARD_PROMPT
            } else {
                IMAGE_GENERATION_SOURCE_VIDEO_FIRST_FRAME_PROMPT
            };
            let prompt_ids: HashMap<_, _> =
                rows.iter().map(|row| (row.id, row.shot_number)).collect();
            for image in images {
                let metadata = image.metadata_json.as_ref();
                if image_generation_source(metadata) == Some(source)
                    && let Some(number) =
                        image_generation_prompt_id(metadata).and_then(|id| prompt_ids.get(&id))
                {
                    image_ids.entry(*number).or_insert(image.id);
                }
            }
        }
    }
    if system_frames
        && mode == FinalPromptMode::Storyboard
        && !image_ids.contains_key(&unit.unit_number)
    {
        return Err(AppError::InvalidArgument(format!(
            "当前章节分镜板不完整：缺少第 {} 个视频单元分镜板，请在当前片段配置中点击分镜板槽位生成对应图片",
            unit.unit_number,
        )));
    }
    if rows.len() != count {
        return Err(AppError::InvalidArgument(format!(
            "当前章节{label}不完整：需要 {count} 条，当前 {} 条，请先生成完整{label}",
            rows.len(),
        )));
    }
    let mut allowed =
        available_video_image_ids(available_assets, &input.recipe.reference_image_ids)?;
    allowed.extend(image_ids.values().copied());
    let mut frames = Vec::with_capacity(count);
    let mut reference_ids = Vec::new();
    let mut seen_ids = HashSet::new();
    for row in rows {
        let mut frame = saved_frame_prompt(row, key, label)?;
        validate_frame(
            &frame,
            row.shot_number,
            (unit.unit_number, &unit.prompt_segment.aspect_ratio),
            mode,
            label,
            &allowed,
        )?;
        frame.frame_number = match (mode, row.shot_number) {
            (FinalPromptMode::Boundary, 2) => unit
                .end_frame_number
                .ok_or_else(|| AppError::InvalidArgument("目标片段缺少结束边界帧编号".into()))?,
            _ => unit.unit_number,
        };
        reference_ids.extend(
            image_ids
                .get(&row.shot_number)
                .copied()
                .into_iter()
                .chain(frame.reference_image_ids.iter().copied())
                .filter(|id| seen_ids.insert(*id)),
        );
        frames.push(frame);
    }
    reference_ids.extend(
        input
            .recipe
            .reference_image_ids
            .iter()
            .copied()
            .filter(|id| seen_ids.insert(*id)),
    );
    Ok(FinalPromptFrames {
        frames,
        reference_ids,
    })
}

fn validate_frame(
    frame: &VideoFramePrompt,
    number: i32,
    target: (i32, &str),
    mode: FinalPromptMode,
    label: &str,
    allowed: &HashSet<i64>,
) -> Result<(), AppError> {
    let (segment_number, aspect_ratio) = target;
    if frame.frame_number != number {
        return Err(AppError::InvalidArgument(format!(
            "已保存{label} #{number} 的 frame_number 必须等于存储编号，实际为 {}",
            frame.frame_number,
        )));
    }
    if mode == FinalPromptMode::Storyboard {
        return validate_storyboard_frame(frame, aspect_ratio, &[segment_number], allowed);
    }
    if frame.aspect_ratio != aspect_ratio || frame.segment_numbers.first() != Some(&segment_number)
    {
        return Err(AppError::InvalidArgument(format!(
            "已保存{label} #{number} 的片段或画幅与当前片段不一致，请重新生成{label}",
        )));
    }
    ensure_video_reference_ids_known(&frame.reference_image_ids, allowed, label)?;
    if mode == FinalPromptMode::FirstFrame {
        if frame.duration_secs < 1
            || frame.segment_numbers.len() != 1
            || !frame.storyboard_panels.is_empty()
        {
            return Err(AppError::InvalidArgument(
                "已保存的初始首帧提示词结构无效，请重新生成首帧提示词".into(),
            ));
        }
        validate_reference_label_text(
            &frame.frame_prompt,
            "初始首帧 frame_prompt",
            frame.reference_image_ids.len(),
        )?;
        validate_reference_label_text(
            &frame.negative_prompt,
            "初始首帧 negative_prompt",
            frame.reference_image_ids.len(),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_first_frame_keeps_its_duration_but_must_match_the_target_and_assets() {
        let mut frame = VideoFramePrompt {
            frame_number: 1,
            title: "首帧".into(),
            scene_summary: "门口".into(),
            storyboard_panels: Vec::new(),
            frame_prompt: "角色站在门口。".into(),
            blocking_state: Value::Null,
            lighting_state: Value::Null,
            negative_prompt: String::new(),
            duration_secs: 15,
            aspect_ratio: "16:9".into(),
            reference_image_ids: vec![59],
            segment_numbers: vec![2],
        };
        let verify = |frame: &VideoFramePrompt, ids: HashSet<i64>| {
            validate_frame(
                frame,
                1,
                (2, "16:9"),
                FinalPromptMode::FirstFrame,
                "首帧提示词",
                &ids,
            )
        };
        verify(&frame, HashSet::from([59])).unwrap();
        assert!(verify(&frame, HashSet::new()).is_err());
        frame.aspect_ratio = "9:16".into();
        assert!(verify(&frame, HashSet::from([59])).is_err());
    }
}
