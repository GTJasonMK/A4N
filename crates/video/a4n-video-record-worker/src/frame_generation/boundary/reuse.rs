use std::collections::{HashMap, HashSet};

use a4n_db::{DatabaseConnection, TransactionTrait};
use a4n_domain::{
    collaboration::ProjectAccessRole,
    image::{
        IMAGE_GENERATION_SOURCE_VIDEO_BOUNDARY_FRAME_PROMPT, image_generation_prompt_id,
        image_generation_source,
    },
    video_prompt::{ChapterVideoPromptRecord, STATUS_RUNNING, UpdateChapterVideoPromptRecordInput},
};
use a4n_error::AppError;
use a4n_video_contract::VideoSegmentPlanV2;
use a4n_video_host_contract::{
    prompt_context::{
        available_video_image_ids, boundary_frame_image_ids,
        prompt_matches_generation_context_for_workflow,
    },
    prompt_output::{VideoFramePrompt, saved_frame_prompt, validate_boundary_frame_image_binding},
};
use serde_json::{Value, json};

use super::FrameGeneration;

pub(super) async fn load_prefix(
    db: &DatabaseConnection,
    user_id: i64,
    generation: &FrameGeneration<'_>,
    existing: &[ChapterVideoPromptRecord],
) -> Result<(Vec<ChapterVideoPromptRecord>, HashMap<i32, i64>), AppError> {
    let input = &generation.input;
    let mut images = a4n_db::video::read_models::generated_images_for_projects_chapter_by_id_desc(
        db,
        &[input.project_id],
        input.chapter_id,
    )
    .await?;
    let prompt_ids = existing.iter().map(|row| row.id).collect::<HashSet<_>>();
    for image in &images {
        let metadata = image.metadata_json.as_ref();
        if image_generation_source(metadata)
            == Some(IMAGE_GENERATION_SOURCE_VIDEO_BOUNDARY_FRAME_PROMPT)
            && let Some(id) = image_generation_prompt_id(metadata)
            && !prompt_ids.contains(&id)
        {
            return Err(AppError::InvalidArgument(format!(
                "边界帧图片 {} 仍引用已删除的提示词 {id}，不能重新生成边界帧提示词；请先删除该孤立边界帧图片",
                image.id,
            )));
        }
    }
    if input.regenerate_existing {
        return Ok((Vec::new(), HashMap::new()));
    }

    let frame_numbers = input.kind.frame_numbers(generation.unit.unit_number);
    let matching = generation.matching_context();
    let image_rows = frame_numbers
        .clone()
        .filter_map(|number| {
            existing.iter().find(|row| {
                row.shot_number == number
                    && row.status != STATUS_RUNNING
                    && matching.matches_frame_image_source(row)
            })
        })
        .collect::<Vec<_>>();
    let image_ids = if image_rows.is_empty() {
        HashMap::new()
    } else {
        let mut inherited_projects =
            a4n_db::video::video_asset_project_ids_record(db, input.project_id).await?;
        inherited_projects.retain(|id| *id != input.project_id);
        images.extend(
            a4n_db::video::read_models::generated_images_for_projects_chapter_by_id_desc(
                db,
                &inherited_projects,
                input.chapter_id,
            )
            .await?,
        );
        images.sort_unstable_by_key(|image| std::cmp::Reverse(image.id));
        boundary_frame_image_ids(&image_rows, images)
    };
    let mut allowed_ids = available_video_image_ids(
        &generation.materials.available_assets,
        &input.reference_image_ids,
    )?;
    allowed_ids.extend(image_ids.values().copied());
    let mut rows = Vec::new();
    for number in frame_numbers {
        let Some(row) = existing.iter().find(|row| {
            row.shot_number == number
                && row.status != STATUS_RUNNING
                && row.duration_secs == generation.unit.duration_secs
                && prompt_matches_generation_context_for_workflow(row, matching)
        }) else {
            break;
        };
        let previous_image = image_ids.get(&(number - 1)).copied();
        let row = repair_previous_image(db, user_id, row.clone(), previous_image).await?;
        if let Err(error) =
            saved_frame_prompt(&row, "boundary_frame", "边界帧提示词").and_then(|frame| {
                validate_saved_frame(
                    &frame,
                    number,
                    &generation.unit.prompt_segment,
                    &allowed_ids,
                    previous_image,
                )
            })
        {
            tracing::info!(prompt_id = row.id, %error, "已保存边界帧提示词不可复用，将从该帧开始重新生成");
            break;
        }
        rows.push(row);
    }
    Ok((rows, image_ids))
}

fn validate_saved_frame(
    frame: &VideoFramePrompt,
    number: i32,
    segment: &VideoSegmentPlanV2,
    allowed_ids: &HashSet<i64>,
    previous_image: Option<i64>,
) -> Result<(), AppError> {
    if frame.frame_number != number
        || frame.segment_numbers != [segment.segment_number]
        || frame.duration_secs != segment.duration_secs
        || frame.aspect_ratio != segment.aspect_ratio
        || !frame.storyboard_panels.is_empty()
    {
        return Err(AppError::InvalidArgument(format!(
            "已保存边界帧 #{number} 与当前视频片段不一致"
        )));
    }
    validate_boundary_frame_image_binding(frame, allowed_ids, previous_image)
}

async fn repair_previous_image(
    db: &DatabaseConnection,
    user_id: i64,
    row: ChapterVideoPromptRecord,
    previous_image: Option<i64>,
) -> Result<ChapterVideoPromptRecord, AppError> {
    let Some(previous_image) = previous_image else {
        return Ok(row);
    };
    let Some(stored) = row.reference_image_ids_json.as_ref() else {
        return Ok(row);
    };
    let mut ids = serde_json::from_value::<Vec<i64>>(stored.clone()).map_err(|error| {
        AppError::InvalidArgument(format!("reference_image_ids_json 无效：{error}"))
    })?;
    if ids.iter().any(|id| *id <= 0) {
        return Err(AppError::InvalidArgument(
            "reference_image_ids_json 必须为正整数数组".into(),
        ));
    }
    if ids.contains(&previous_image) {
        return Ok(row);
    }
    let Some(last) = ids.last_mut() else {
        return Ok(row);
    };
    if !a4n_db::video::generated_image_ids_by_ids(db, &[*last])
        .await?
        .is_empty()
    {
        return Ok(row);
    }
    *last = previous_image;
    let mut seen = HashSet::new();
    ids.retain(|id| seen.insert(*id));
    let ids = json!(ids);
    let mut metadata = row.metadata_json.clone();
    if let Some(frame) = metadata
        .as_mut()
        .and_then(|value| value.get_mut("boundary_frame"))
        .and_then(Value::as_object_mut)
    {
        frame.insert("reference_image_ids".into(), ids.clone());
    }
    let txn = db.begin().await?;
    a4n_db::collaboration::verify_project_permission(
        &txn,
        row.project_id,
        user_id,
        ProjectAccessRole::Editor,
    )
    .await?;
    a4n_db::generation::require_project_lifecycle_active(&txn, user_id, row.project_id)
        .await
        .map_err(a4n_db::video::VideoDbError::from)?;
    let repaired = a4n_db::video::read_models::update_chapter_video_prompt_record(
        &txn,
        row,
        UpdateChapterVideoPromptRecordInput {
            reference_image_ids_json: Some(Some(ids)),
            metadata_json: metadata,
            ..Default::default()
        },
    )
    .await?;
    txn.commit().await?;
    Ok(repaired)
}

#[cfg(test)]
#[test]
fn saved_tail_requires_the_current_segment_and_previous_image_in_slot_one() {
    let segment = crate::tests::segment(3);
    let mut frame = VideoFramePrompt {
        frame_number: 2,
        title: "尾帧".into(),
        scene_summary: "镜头结束".into(),
        storyboard_panels: vec![],
        frame_prompt: "参考图 1 保持画面连续性。".into(),
        blocking_state: Value::Null,
        lighting_state: Value::Null,
        negative_prompt: "避免光线突变".into(),
        duration_secs: 6,
        aspect_ratio: "16:9".into(),
        reference_image_ids: vec![13, 3],
        segment_numbers: vec![3],
    };
    let allowed = HashSet::from([3, 13]);
    validate_saved_frame(&frame, 2, &segment, &allowed, Some(13)).unwrap();
    assert!(validate_saved_frame(&frame, 2, &segment, &HashSet::from([3]), None).is_err());
    frame.reference_image_ids.swap(0, 1);
    assert!(validate_saved_frame(&frame, 2, &segment, &allowed, Some(13)).is_err());
    frame.reference_image_ids.swap(0, 1);
    frame.segment_numbers = vec![2];
    assert!(validate_saved_frame(&frame, 2, &segment, &allowed, Some(13)).is_err());
}
