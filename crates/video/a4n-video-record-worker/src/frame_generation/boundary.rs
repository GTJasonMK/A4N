use std::borrow::Cow;

use a4n_domain::video_prompt::{
    ChapterVideoPromptRecord, ChapterVideoPromptRecordFields, ChapterVideoPromptSyncDraft,
    ChapterVideoPromptSyncPolicy, STATUS_RUNNING,
};
use a4n_error::AppError;
use a4n_video_contract::VideoSegmentPlanV2;
use a4n_video_host_contract::{
    frame_generation::{FramePromptHost, frame_reference_image_ids},
    preparation::{PublishChapterVideoPromptsInput, VideoPreparationPort},
    prompt_context::FramePromptMode,
    prompt_output::{VideoFramePrompt, saved_frame_prompt},
};
use serde_json::{Value, json};

use crate::VideoRecordApplication;

use super::{FrameGeneration, committed, report};

mod reuse;

const BOUNDARY_FRAME_COUNT: usize = 2;
const FINAL_MESSAGE: &str = "边界帧提示词记录已更新";

impl VideoRecordApplication {
    pub(super) async fn run_boundary_frames(
        &self,
        user_id: i64,
        generation: FrameGeneration<'_>,
        host: &mut dyn FramePromptHost,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
        let input = &generation.input;
        let db = self.database.connection();
        report(host, 60, "视频片段已规划，正在检查边界帧断点").await?;
        let mut existing = boundary_records(db, &generation).await?;
        let (mut rows, image_ids) = reuse::load_prefix(db, user_id, &generation, &existing).await?;
        if rows.len() == BOUNDARY_FRAME_COUNT {
            a4n_db::generation::require_project_lifecycle_active(db, user_id, input.project_id)
                .await
                .map_err(a4n_db::video::VideoDbError::from)?;
            for row in &rows {
                committed(host, row.shot_number, "已复用边界帧提示词").await?;
            }
            report(host, 100, FINAL_MESSAGE).await?;
            return Ok(rows);
        }

        let initial_count = rows.len();
        let count = (input.prompt_batch_size as usize).min(BOUNDARY_FRAME_COUNT - initial_count);
        let mut drafts = rows.iter().map(saved_draft).collect::<Vec<_>>();
        for index in 0..count {
            if index > 0 {
                existing = boundary_records(db, &generation).await?;
            }
            let mut checked = Vec::new();
            for row in std::mem::take(&mut existing) {
                if row.status == STATUS_RUNNING {
                    a4n_db::video::prompts::consistency::ensure_chapter_video_prompt_stages_mutable_skipping_generated_images(
                        db, &checked, "删除",
                    ).await?;
                    return Err(AppError::InvalidArgument(format!(
                        "当前章节已有边界帧提示词 #{} 正在运行，不能继续生成边界帧提示词",
                        row.shot_number,
                    )));
                }
                if !rows.iter().any(|kept| kept.id == row.id) {
                    checked.push(row);
                }
            }
            a4n_db::video::prompts::consistency::ensure_chapter_video_prompt_stages_mutable_skipping_generated_images(
                db, &checked, "删除",
            ).await?;

            let frame_number = i32::try_from(initial_count + index + 1)
                .expect("boundary frames have two positions");
            let action = if input.regenerate_existing {
                "正在重新生成"
            } else {
                "正在生成"
            };
            let message = format!(
                "{action}边界帧提示词：正在生成第 {frame_number}/{BOUNDARY_FRAME_COUNT} 张边界帧，本批第 {}/{} 条",
                index + 1,
                input.prompt_batch_size,
            );
            let start = if frame_number == 1 { 60 } else { 75 };
            report(host, start, &message).await?;
            let previous_frame = rows
                .last()
                .map(|row| saved_frame_prompt(row, "boundary_frame", "边界帧提示词"))
                .transpose()?;
            let previous_image = image_ids.get(&(frame_number - 1)).copied();
            let assets = assets_with_previous_boundary_frame(
                &generation.materials.available_assets,
                previous_image,
                previous_frame.as_ref(),
            );
            let references = json!(frame_reference_image_ids(
                &input.reference_image_ids,
                previous_image
            ));
            let context = generation.prepare_context(
                FramePromptMode::Boundary {
                    current_frame: Cow::Owned(boundary_context(
                        &generation.unit.prompt_segment,
                        frame_number,
                        previous_frame.as_ref(),
                        previous_image,
                    )),
                },
                &assets,
                &references,
            )?;
            let draft = generation
                .generate(host, context, frame_number, previous_image, &message)
                .await?;
            drafts.push(draft);
            let more_frames = index + 1 < count;
            // A forced regeneration must still check earlier proposed changes at the final write.
            let publish = if input.regenerate_existing && more_frames {
                drafts.clone()
            } else {
                std::mem::take(&mut drafts)
            };
            rows = self
                .publish_chapter_prompts(
                    user_id,
                    PublishChapterVideoPromptsInput {
                        project_id: input.project_id,
                        chapter_id: input.chapter_id,
                        drafts: publish,
                        policy: ChapterVideoPromptSyncPolicy {
                            preserve_frame_prompts_with_generated_images: !input
                                .regenerate_existing
                                || more_frames,
                            ..Default::default()
                        },
                    },
                )
                .await?;
            if more_frames {
                if input.regenerate_existing {
                    for draft in &mut drafts {
                        draft.generation_trace = None;
                    }
                } else {
                    drafts = rows.iter().map(saved_draft).collect();
                }
            }
            committed(
                host,
                frame_number,
                &format!(
                    "边界帧提示词第 {}/{} 张已保存，本批已生成 {} 条",
                    rows.len(),
                    BOUNDARY_FRAME_COUNT,
                    index + 1,
                ),
            )
            .await?;
        }
        let message = if rows.len() == BOUNDARY_FRAME_COUNT {
            format!("边界帧提示词已全部生成，共 {BOUNDARY_FRAME_COUNT}/{BOUNDARY_FRAME_COUNT} 条")
        } else {
            format!(
                "本批已生成 {count} 条边界帧提示词，当前共 {}/{BOUNDARY_FRAME_COUNT} 条",
                rows.len()
            )
        };
        report(host, 90, &message).await?;
        report(host, 100, FINAL_MESSAGE).await?;
        Ok(rows)
    }
}

async fn boundary_records(
    db: &a4n_db::DatabaseConnection,
    generation: &FrameGeneration<'_>,
) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
    let input = &generation.input;
    Ok(
        a4n_db::video::read_models::chapter_video_prompt_workflow_records(
            db,
            input.project_id,
            input.chapter_id,
            input.kind.prompt_type(),
            input.kind.workflow_mode(),
            false,
        )
        .await?,
    )
}

fn saved_draft(row: &ChapterVideoPromptRecord) -> ChapterVideoPromptSyncDraft {
    ChapterVideoPromptSyncDraft {
        fields: ChapterVideoPromptRecordFields {
            project_id: row.project_id,
            chapter_id: row.chapter_id,
            style: row.style.clone(),
            prompt_type: row.prompt_type.clone(),
            workflow_mode: row.workflow_mode.clone(),
            shot_number: row.shot_number,
            title: row.title.clone(),
            scene_summary: row.scene_summary.clone(),
            visual_prompt: row.visual_prompt.clone(),
            motion_prompt: row.motion_prompt.clone(),
            negative_prompt: row.negative_prompt.clone(),
            duration_secs: row.duration_secs,
            aspect_ratio: row.aspect_ratio.clone(),
            reference_image_ids_json: row.reference_image_ids_json.clone(),
            metadata_json: row.metadata_json.clone(),
        },
        generation_trace: None,
    }
}

fn assets_with_previous_boundary_frame<'a>(
    assets: &'a Value,
    previous_image: Option<i64>,
    previous_frame: Option<&VideoFramePrompt>,
) -> Cow<'a, Value> {
    let Some((image_id, items)) = previous_image.zip(assets.as_array()) else {
        return Cow::Borrowed(assets);
    };
    if items
        .iter()
        .any(|asset| asset["image_id"].as_i64() == Some(image_id))
    {
        return Cow::Borrowed(assets);
    }
    let display_order = items
        .iter()
        .filter_map(|asset| asset["display_order"].as_u64())
        .max()
        .unwrap_or(items.len() as u64)
        + 1;
    let mut expanded = items.clone();
    expanded.push(json!({
        "image_id": image_id,
        "display_order": display_order,
        "display_label": format!("参考图 {display_order}"),
        "role": "video_key_frame",
        "label": previous_frame.map(|frame| frame.title.as_str())
            .filter(|text| !text.trim().is_empty()).unwrap_or("已生成边界帧"),
        "description": previous_frame.map(|frame| format!("已生成边界帧 #{} 的实际画面。画面状态：{}", frame.frame_number, frame.scene_summary)),
        "prompt_excerpt": previous_frame.map(|frame| frame.frame_prompt.as_str()),
        "selection_reason": "boundary_frame_continuity",
        "profile_kind": Value::Null,
        "profile_id": Value::Null,
        "is_primary": false,
        "is_favorite": false,
    }));
    Cow::Owned(Value::Array(expanded))
}

fn boundary_context(
    target: &VideoSegmentPlanV2,
    frame_number: i32,
    previous_frame: Option<&VideoFramePrompt>,
    previous_image: Option<i64>,
) -> Value {
    let first = frame_number == 1;
    let mut segment = target.clone();
    // Current-frame JSON numbers the single execution unit locally. Its source segment keeps the target number.
    segment.segment_number = 1;
    json!({
        "frame_number": frame_number,
        "total_frame_count": BOUNDARY_FRAME_COUNT,
        "role": if first { "chain_start" } else { "chain_end" },
        "expected_segment_numbers": [target.segment_number],
        "required_duration_secs": target.duration_secs,
        "required_aspect_ratio": target.aspect_ratio,
        "previous_frame": previous_frame.map(|frame| json!({
            "frame_number": frame.frame_number,
            "title": frame.title,
            "scene_summary": frame.scene_summary,
            "frame_prompt": frame.frame_prompt,
            "blocking_state": frame.blocking_state,
            "lighting_state": frame.lighting_state,
            "segment_numbers": frame.segment_numbers,
        })),
        "previous_frame_image": previous_image.map(|_| json!({
            "slot_index": 1,
            "slot_label": "参考图 1",
            "usage": "已生成的上一张边界帧画面；后端会把它绑定为参考图 1",
        })),
        "reference_slot_instruction": if first {
            "后端提供的 constraints.reference_slots 顺序就是本帧成图输入顺序；frame_prompt 只能按槽位顺序写参考图 1、参考图 2，不得输出 reference_image_ids，也不得写 image_id、图片 ID、available_assets、候选素材标签或原始图片数字 ID。"
        } else {
            "如果 previous_frame_image 存在，后端会把上一帧实际图片绑定为参考图 1；其他素材按 constraints.reference_slots 后续顺序称为参考图 2、参考图 3。不要输出 reference_image_ids，不得写 image_id、图片 ID、available_assets、候选素材标签或原始图片数字 ID。"
        },
        "previous_segment": (!first).then_some(&segment),
        "current_segment": &segment,
        "next_segment": Value::Null,
        "continuity_instruction": if first {
            "这是整条视频执行链的首个边界帧，不要编造上一帧；必须建立人物、场景锚点、构图、道具和光源基准。"
        } else {
            "这是整条视频执行链的最终边界帧；必须稳定留下最后单元结束时的人物姿态、空间锚点、道具状态、情绪和镜头方向。"
        },
    })
}

#[cfg(test)]
#[test]
fn previous_boundary_image_is_projected_as_the_first_reference() {
    let assets = json!([
        {"image_id": 3, "display_order": 1, "display_label": "参考图 1"},
        {"image_id": 9, "display_order": 2, "display_label": "参考图 2"},
    ]);
    let combined = assets_with_previous_boundary_frame(&assets, Some(13), None);
    assert_eq!(combined[2]["image_id"], 13);
    assert_eq!(combined[2]["display_label"], "参考图 3");
    assert_eq!(frame_reference_image_ids(&[3, 9, 13], Some(13)), [13, 3, 9]);

    let context = boundary_context(&crate::tests::segment(3), 2, None, Some(13));
    assert_eq!(context["current_segment"]["segment_number"], 1);
    assert_eq!(context["expected_segment_numbers"], json!([3]));
    assert_eq!(context["previous_frame_image"]["slot_label"], "参考图 1");
    assert!(context["previous_frame_image"].get("image_id").is_none());
}
