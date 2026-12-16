use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

use a4n_domain::video_prompt::ChapterVideoPromptRecord;
use a4n_error::AppError;
use a4n_progress::ProgressSpan;
use a4n_video_contract::{
    VideoSegmentPlanV2, VideoShootingScriptIdentityV1, carry_forward_video_segment_recipes,
    default_video_segment_recipes,
};
use a4n_video_host_contract::{
    preparation::{VideoSegmentPlanShot, VideoSegmentPlanShotSource, VideoSegmentPlanValidation},
    segment_plan::{
        GenerateVideoSegmentPlanInput, SegmentPlanHost, SegmentPlanHostReply,
        SegmentPlanHostRequest, SegmentPlanProgress, SegmentPlanProgressKind, SegmentPlanShot,
        SegmentPlanShotOutput, VIDEO_SEGMENT_PLAN_PROGRESS_MESSAGE, VIDEO_SEGMENT_PLAN_PROMPT_NAME,
    },
};
use serde_json::{Value, json};

use crate::VideoRecordApplication;

use super::{
    publication::{
        PublishVideoSegmentPlanInput, PublishedVideoSegmentPlan, VideoSegmentPlanPublication,
        load_published_segment_plan, require_segment_plan_run,
    },
    validate_video_segment_plan,
};

struct CompletedShot {
    segment: VideoSegmentPlanV2,
    raw: Option<String>,
}

impl VideoRecordApplication {
    pub(crate) async fn run_segment_plan(
        &self,
        user_id: i64,
        input: GenerateVideoSegmentPlanInput<'_>,
        host: &mut dyn SegmentPlanHost,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
        self.verify_editor(input.project_id, user_id).await?;
        let db = self.database.connection();
        let run = a4n_db::workflow::workflow_run_model_by_id(db, input.workflow_run_id).await?;
        require_segment_plan_run(&run, input.project_id, input.chapter_id)?;

        let shots = input
            .scenes
            .iter()
            .flat_map(|scene| scene.shots.iter().map(move |shot| (shot, &scene.context)))
            .collect::<Vec<_>>();
        let total = shots.len();
        if total == 0 {
            return Err(AppError::InvalidArgument(
                "视频片段规划必须基于至少一个导演镜头".into(),
            ));
        }
        let mut shot_ids = HashSet::with_capacity(total);
        for (shot, _) in &shots {
            let id = shot.validation.source_shot_id.as_ref();
            if !shot_ids.insert(id) {
                return Err(AppError::InvalidArgument(format!(
                    "视频片段规划的 source_shot_id {id} 不唯一",
                )));
            }
        }
        let span_order = input
            .source_span_ids
            .iter()
            .enumerate()
            .map(|(index, id)| (id.as_str(), index))
            .collect::<HashMap<_, _>>();
        let previous = if input.load_previous_plan {
            load_published_segment_plan(db, input.project_id, input.chapter_id).await?
        } else {
            None
        };
        let mut completed: Vec<Option<CompletedShot>> = (0..total).map(|_| None).collect();
        let mut pending = Vec::new();
        let mut restored_count = 0;
        let mut reused = Vec::new();
        for (index, (shot, _)) in shots.iter().enumerate() {
            let validation = &shot.validation;
            let id = validation.source_shot_id.as_ref();
            let ids = ordered_source_span_ids(&validation.source_span_ids, &span_order)?;
            if input.reuse_published_shots
                && let Some(previous) = &previous
                && let Some(segment) = reuse_published_shot(
                    previous,
                    &input.shooting_script_identity,
                    validation,
                    &ids,
                )?
            {
                reused.push(id.to_owned());
                completed[index] = Some(CompletedShot { segment, raw: None });
                continue;
            }
            let output = host
                .step(SegmentPlanHostRequest::Prepare {
                    index,
                    source_span_ids: ids,
                    reference_context: segment_plan_reference_context(&shots, index),
                })
                .await?;
            let SegmentPlanHostReply::Prepared(output) = output else {
                return Err(unexpected_reply());
            };
            if let Some(output) = output {
                completed[index] = Some(checked_shot_output(id, output)?);
                restored_count += 1;
            } else {
                pending.push(index);
            }
        }

        let completed_count = restored_count + reused.len();
        let progress_span = pending_progress_span(completed_count, total);
        if completed_count > 0 {
            let draft_text = completed
                .iter()
                .enumerate()
                .filter_map(|(index, shot)| shot.as_ref().map(|shot| (index, shot)))
                .map(|(index, shot)| segment_plan_draft_text(index + 1, &shot.segment))
                .collect::<Vec<_>>()
                .concat();
            let mut message = format!(
                "{VIDEO_SEGMENT_PLAN_PROGRESS_MESSAGE}（已恢复 {restored_count} 个镜头断点，复用 {} 个已发布镜头",
                reused.len(),
            );
            if !pending.is_empty() {
                message.push_str(&format!("，剩余 {} 个镜头继续生成", pending.len()));
            }
            message.push('）');
            report(
                host,
                progress_span.start(),
                message,
                SegmentPlanProgressKind::Restored {
                    item_index: completed_count,
                    item_total: total,
                    draft_text,
                },
            )
            .await?;
        }

        let pending_total = pending.len();
        let mut last_trace = None;
        for (position, index) in pending.into_iter().enumerate() {
            let id = shots[index].0.validation.source_shot_id.as_ref();
            let span = progress_span.split(position, pending_total);
            let output = host
                .step(SegmentPlanHostRequest::Generate {
                    index,
                    progress_start: span.start(),
                    progress_end: span.end(),
                })
                .await?;
            let SegmentPlanHostReply::Generated(output) = output else {
                return Err(unexpected_reply());
            };
            let shot_output = checked_shot_output(id, output)?;
            let segments = std::slice::from_ref(&shot_output.segment);
            let recipes = match &previous {
                Some(previous) => carry_forward_video_segment_recipes(
                    &previous.segments,
                    &previous.recipes,
                    segments,
                    &input.style,
                    &input.prompt_output_language,
                ),
                None => default_video_segment_recipes(
                    segments,
                    &input.style,
                    &input.prompt_output_language,
                ),
            }
            .map_err(AppError::InvalidArgument)?;
            let reply = host
                .step(SegmentPlanHostRequest::Save {
                    index,
                    recipes: Cow::Owned(recipes),
                })
                .await?;
            let SegmentPlanHostReply::Saved(trace) = reply else {
                return Err(unexpected_reply());
            };
            last_trace = trace;
            let draft_text = segment_plan_draft_text(index + 1, &shot_output.segment);
            completed[index] = Some(shot_output);
            self.publish_shared_segment_plan(
                user_id,
                publication_input(
                    &input,
                    previous.is_some(),
                    stage_outputs(&shots, &completed),
                    VideoSegmentPlanPublication::Partial {
                        reused_source_shot_ids: reused.clone(),
                    },
                ),
            )
            .await?;
            report(
                host,
                span.end(),
                format!("{VIDEO_SEGMENT_PLAN_PROGRESS_MESSAGE}（镜头 #{id} 已发布）"),
                SegmentPlanProgressKind::Published {
                    source_shot_id: id.to_owned(),
                    item_position: index + 1,
                    item_total: total,
                    draft_text,
                },
            )
            .await?;
        }

        report(
            host,
            91,
            "所有镜头已保存，正在汇总校验片段规划".into(),
            SegmentPlanProgressKind::Progress,
        )
        .await?;
        let stage_outputs = stage_outputs(&shots, &completed);
        let mut scoped_segments = Vec::with_capacity(total);
        for (index, shot) in completed.into_iter().enumerate() {
            let mut segment = shot
                .ok_or_else(|| AppError::InvalidState {
                    current: "missing_segment_plan_shot".into(),
                    operation: format!("汇总视频片段规划镜头 #{}", index + 1),
                })?
                .segment;
            segment.segment_number = i32::try_from(index + 1).map_err(|_| {
                AppError::InvalidArgument("视频分段规划 segment_number 超出 i32 范围".into())
            })?;
            scoped_segments.push(segment);
        }
        let scoped_segment_count = scoped_segments.len();
        let scoped_segment_plan_sha256 =
            a4n_domain::source_text_hash(&serde_json::to_string(&scoped_segments)?);
        let reused = reused.into_iter().collect::<HashSet<_>>();
        scoped_segments.retain(|segment| !reused.contains(&segment.source_shot_id));
        report(
            host,
            95,
            "片段规划校验完成，正在提交正式记录".into(),
            SegmentPlanProgressKind::Progress,
        )
        .await?;
        let rows = self
            .publish_shared_segment_plan(
                user_id,
                publication_input(
                    &input,
                    previous.is_some(),
                    stage_outputs,
                    VideoSegmentPlanPublication::Complete {
                        updated_segments: Cow::Owned(scoped_segments),
                        scoped_segment_plan_sha256,
                        scoped_segment_count,
                        trace: last_trace,
                    },
                ),
            )
            .await?;
        report(
            host,
            100,
            "视频片段规划记录已更新".into(),
            SegmentPlanProgressKind::Progress,
        )
        .await?;
        Ok(rows)
    }
}

fn publication_input<'a>(
    input: &'a GenerateVideoSegmentPlanInput<'_>,
    merge_with_published: bool,
    stage_outputs: Value,
    publication: VideoSegmentPlanPublication<'a>,
) -> PublishVideoSegmentPlanInput<'a> {
    PublishVideoSegmentPlanInput {
        project_id: input.project_id,
        chapter_id: input.chapter_id,
        workflow_run_id: input.workflow_run_id,
        style: Cow::Borrowed(&input.style),
        prompt_output_language: Cow::Borrowed(&input.prompt_output_language),
        duration_secs: input.duration_secs,
        aspect_ratio: Cow::Borrowed(&input.aspect_ratio),
        source_metadata: Cow::Borrowed(&input.source_metadata),
        shooting_script_identity: Cow::Borrowed(&input.shooting_script_identity),
        source_shot_order: Cow::Borrowed(&input.source_shot_order),
        source_complete: input.source_complete,
        merge_with_published,
        stage_outputs,
        publication,
    }
}

fn ordered_source_span_ids(
    source_span_ids: &[String],
    span_order: &HashMap<&str, usize>,
) -> Result<Vec<String>, AppError> {
    let mut seen = HashSet::new();
    let mut ids = source_span_ids
        .iter()
        .filter(|id| seen.insert(id.as_str()))
        .map(|id| {
            let index = span_order.get(id.as_str()).ok_or_else(|| {
                AppError::InvalidArgument("视频输入引用了不存在的原文片段".into())
            })?;
            Ok((*index, id))
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    ids.sort_unstable_by_key(|(index, _)| *index);
    Ok(ids.into_iter().map(|(_, id)| id.clone()).collect())
}

fn reuse_published_shot(
    previous: &PublishedVideoSegmentPlan,
    source: &VideoShootingScriptIdentityV1,
    shot: &VideoSegmentPlanShot<'_>,
    source_span_ids: &[String],
) -> Result<Option<VideoSegmentPlanV2>, AppError> {
    let id = shot.source_shot_id.as_ref();
    if !previous.source.matches_shot(
        &source.source_content_sha256,
        id,
        source.shot_fingerprints.get(id),
    ) {
        return Ok(None);
    }
    let segments = previous
        .segments
        .iter()
        .filter(|segment| segment.source_shot_id == id)
        .cloned()
        .collect::<Vec<_>>();
    if segments.is_empty() {
        return Ok(None);
    }
    let segments = validate_video_segment_plan(VideoSegmentPlanValidation::Shot {
        shot: shot.clone(),
        source_span_ids: source_span_ids.to_vec(),
        source: VideoSegmentPlanShotSource::Published { segments },
    })?;
    one_segment(id, segments).map(Some)
}

fn one_segment(
    source_shot_id: &str,
    segments: Vec<VideoSegmentPlanV2>,
) -> Result<VideoSegmentPlanV2, AppError> {
    match <[_; 1]>::try_from(segments) {
        Ok([segment]) if segment.source_shot_id == source_shot_id => Ok(segment),
        _ => Err(AppError::InvalidState {
            current: "invalid_validated_segment_plan_shot".into(),
            operation: format!("汇总视频片段规划镜头 #{source_shot_id}"),
        }),
    }
}

fn checked_shot_output(
    source_shot_id: &str,
    output: SegmentPlanShotOutput,
) -> Result<CompletedShot, AppError> {
    Ok(CompletedShot {
        segment: one_segment(source_shot_id, output.segments)?,
        raw: Some(output.raw),
    })
}

fn segment_plan_reference_context(shots: &[(&SegmentPlanShot<'_>, &Value)], index: usize) -> Value {
    let previous = index
        .checked_sub(1)
        .and_then(|index| shots.get(index))
        .map(|(shot, _)| {
            json!({
                "source_shot_id": shot.validation.source_shot_id, "end_state": shot.end_state,
                "camera_end_state": shot.camera_end_state, "transition_out": shot.transition_out,
            })
        });
    let next = shots.get(index + 1).map(|(shot, _)| {
        json!({
            "source_shot_id": shot.validation.source_shot_id, "start_state": shot.start_state,
            "camera_start_state": shot.camera_start_state, "transition_in": shot.transition_in,
        })
    });
    json!({"scene_context": shots[index].1, "surrounding_shots": {"previous_end": previous, "next_start": next}})
}

fn stage_outputs(
    shots: &[(&SegmentPlanShot<'_>, &Value)],
    completed: &[Option<CompletedShot>],
) -> Value {
    let outputs = shots
        .iter()
        .zip(completed)
        .filter_map(|((shot, _), output)| {
            let output = output.as_ref()?;
            let id = shot.validation.source_shot_id.as_ref();
            Some(match &output.raw {
                Some(raw) => json!({
                    "source_shot_id": id, "prompt_name": VIDEO_SEGMENT_PLAN_PROMPT_NAME, "raw": raw,
                }),
                None => json!({
                    "source_shot_id": id, "prompt_name": VIDEO_SEGMENT_PLAN_PROMPT_NAME,
                    "source": "published_segment_plan",
                }),
            })
        })
        .collect::<Vec<_>>();
    json!({"segment_plan_per_shot": outputs})
}

fn segment_plan_draft_text(shot_index: usize, segment: &VideoSegmentPlanV2) -> String {
    format!(
        "{}\n",
        json!({"shot_index": shot_index, "segments": [segment]})
    )
}

fn pending_progress_span(completed: usize, total: usize) -> ProgressSpan {
    let span = ProgressSpan::new(45, 90);
    let start = match completed.min(total) {
        0 => span.start(),
        count => span.split(count - 1, total).end(),
    };
    ProgressSpan::new(start, span.end())
}

async fn report(
    host: &mut dyn SegmentPlanHost,
    current: u32,
    message: String,
    kind: SegmentPlanProgressKind,
) -> Result<(), AppError> {
    match host
        .step(SegmentPlanHostRequest::Progress(SegmentPlanProgress {
            current,
            message,
            kind,
        }))
        .await?
    {
        SegmentPlanHostReply::ProgressAcknowledged => Ok(()),
        _ => Err(unexpected_reply()),
    }
}

fn unexpected_reply() -> AppError {
    AppError::ConfigError("片段规划收到不匹配的模型会话回复".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_span_reserves_the_progress_already_restored() {
        let fresh = pending_progress_span(0, 100);
        assert_eq!((fresh.start(), fresh.end()), (45, 90));
        let mostly_restored = pending_progress_span(95, 100);
        assert_eq!((mostly_restored.start(), mostly_restored.end()), (87, 90));
        assert_eq!(mostly_restored.split(4, 5).end(), 90);
        let fully_restored = pending_progress_span(100, 100);
        assert_eq!((fully_restored.start(), fully_restored.end()), (90, 90));
    }
}
