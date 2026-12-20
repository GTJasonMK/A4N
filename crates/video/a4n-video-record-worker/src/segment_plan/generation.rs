use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

use a4n_domain::{
    prompt_language::PromptOutputLanguage,
    source_spans::{source_span_context_excerpt, source_spans_for_content},
    video_prompt::ChapterVideoPromptRecord,
};
use a4n_error::AppError;
use a4n_progress::ProgressSpan;
use a4n_video_contract::{
    VIDEO_SEGMENT_RECIPES_METADATA_KEY, VideoExecutionShotV3, VideoSegmentPlanV2,
    VideoShootingScriptIdentityV1, carry_forward_video_segment_recipes,
    default_video_segment_recipes,
};
use a4n_video_host_contract::{
    model_call::{VideoModelCall, VideoModelValidator},
    segment_plan::{
        GenerateVideoSegmentPlanInput, SegmentPlanHost, SegmentPlanProgress,
        SegmentPlanProgressKind, VIDEO_SEGMENT_PLAN_PROGRESS_MESSAGE,
        VIDEO_SEGMENT_PLAN_PROMPT_NAME, VIDEO_SEGMENT_PLAN_SHOT_PREFIX,
    },
};
use serde_json::{Value, json};

use crate::VideoRecordApplication;
use crate::model_request::{
    VideoContextPreviousOutput, build_video_context_packs, prepare_segment_plan_user_context,
    video_prompt_variables,
};
use crate::prompt_materials::{PrepareVideoPromptMaterialsInput, VideoPromptMaterialScope};

use super::{
    VideoSegmentPlanShotSource, VideoSegmentPlanValidation,
    publication::{
        PublishVideoSegmentPlanInput, PublishedVideoSegmentPlan, VideoSegmentPlanPublication,
    },
    reuse::SegmentPlanStart,
    source_projection::video_scenes_from_shooting_script,
    validate_video_segment_plan,
};

struct CompletedShot {
    segment: VideoSegmentPlanV2,
    raw: Option<String>,
}

struct SegmentPlanModelContext<'a> {
    input: &'a GenerateVideoSegmentPlanInput<'a>,
    rendered_rules: String,
    project_context: Option<Value>,
    variables: HashMap<String, Value>,
}

struct ShotValidator<'a> {
    shot: &'a VideoExecutionShotV3,
    source_span_ids: &'a [String],
    segment: Option<VideoSegmentPlanV2>,
}

impl<'a> ShotValidator<'a> {
    fn new(shot: &'a VideoExecutionShotV3, source_span_ids: &'a [String]) -> Self {
        Self {
            shot,
            source_span_ids,
            segment: None,
        }
    }

    fn complete(self, raw: String) -> Result<CompletedShot, AppError> {
        let segment = self
            .segment
            .ok_or_else(|| AppError::ConfigError("Host 未校验视频片段规划输出".into()))?;
        Ok(CompletedShot {
            segment,
            raw: Some(raw),
        })
    }
}

#[async_trait::async_trait]
impl VideoModelValidator for ShotValidator<'_> {
    async fn validate(&mut self, raw: &str) -> Result<Value, AppError> {
        self.segment = None;
        let segments = validate_video_segment_plan(VideoSegmentPlanValidation::Shot {
            shot: self.shot,
            source_span_ids: self.source_span_ids.to_vec(),
            source: VideoSegmentPlanShotSource::Generated { output: raw.into() },
        })?;
        let checkpoint = serde_json::to_value(&segments)?;
        self.segment = Some(one_segment(&self.shot.source_shot_id, segments)?);
        Ok(checkpoint)
    }
}

impl VideoRecordApplication {
    pub(crate) async fn run_segment_plan(
        &self,
        user_id: i64,
        input: GenerateVideoSegmentPlanInput<'_>,
        host: &mut dyn SegmentPlanHost,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
        let materials = self
            .prepare_chapter_prompt_materials(
                user_id,
                PrepareVideoPromptMaterialsInput {
                    project_id: input.project_id,
                    chapter_id: input.chapter_id,
                    source: input.source.borrow(),
                    reference_image_ids: Cow::Borrowed(&input.reference_image_ids),
                    video_library_image_ids: Cow::Borrowed(&input.video_library_image_ids),
                    scope: VideoPromptMaterialScope::Chapter {
                        include_project_context: true,
                    },
                },
            )
            .await?;
        let scenes = video_scenes_from_shooting_script(&input.shooting_script)?;
        let source_spans = source_spans_for_content(
            input.chapter_id,
            materials.chapter_number,
            &input.source.content,
        );
        let source_span_ids = source_spans
            .iter()
            .map(|span| span.id.clone())
            .collect::<Vec<_>>();
        report(
            host,
            20,
            VIDEO_SEGMENT_PLAN_PROGRESS_MESSAGE.into(),
            SegmentPlanProgressKind::Progress,
        )
        .await?;
        let previous = match self
            .start_segment_plan(user_id, &input, &source_span_ids)
            .await?
        {
            SegmentPlanStart::Reused(rows) => {
                report(
                    host,
                    100,
                    "视频片段规划记录已更新".into(),
                    SegmentPlanProgressKind::Progress,
                )
                .await?;
                return Ok(rows);
            }
            SegmentPlanStart::Generate(previous) => previous,
        };
        report(
            host,
            45,
            "已从结构化拍摄剧本构建视频执行投影".into(),
            SegmentPlanProgressKind::Progress,
        )
        .await?;
        let rendered_rules = host.render_rules().await?;

        let scene_contexts = scenes
            .iter()
            .map(|scene| {
                let mut context = serde_json::to_value(scene)?;
                context
                    .as_object_mut()
                    .ok_or_else(|| AppError::InvalidArgument("场景投影必须为 JSON 对象".into()))?
                    .remove("shots");
                Ok(context)
            })
            .collect::<Result<Vec<_>, AppError>>()?;
        let shots = scenes
            .iter()
            .zip(&scene_contexts)
            .flat_map(|(scene, context)| scene.shots.iter().map(move |shot| (shot, context)))
            .collect::<Vec<_>>();
        let total = shots.len();
        if total == 0 {
            return Err(AppError::InvalidArgument(
                "视频片段规划必须基于至少一个导演镜头".into(),
            ));
        }
        let mut shot_ids = HashSet::with_capacity(total);
        for (shot, _) in &shots {
            let id = shot.source_shot_id.as_str();
            if !shot_ids.insert(id) {
                return Err(AppError::InvalidArgument(format!(
                    "视频片段规划的 source_shot_id {id} 不唯一",
                )));
            }
        }
        let span_order = source_spans
            .iter()
            .enumerate()
            .map(|(index, span)| (span.id.as_str(), index))
            .collect::<HashMap<_, _>>();
        let mut completed: Vec<Option<CompletedShot>> = (0..total).map(|_| None).collect();
        let mut pending = Vec::new();
        let mut restored_count = 0;
        let mut reused = Vec::new();
        let variables = video_prompt_variables(
            &input.variables,
            &input.style,
            PromptOutputLanguage::from_code(&input.prompt_output_language)?,
            input.duration_secs,
            &input.aspect_ratio,
            &json!(input.reference_image_ids),
            &materials.available_assets,
        );
        let model_context = SegmentPlanModelContext {
            input: &input,
            rendered_rules,
            project_context: materials.project_context,
            variables,
        };
        for (index, (shot, _)) in shots.iter().enumerate() {
            let id = shot.source_shot_id.as_str();
            let ids = ordered_source_span_ids(&shot.source_span_ids, &span_order)?;
            if !input.regenerate_existing
                && let Some(previous) = &previous
                && let Some(segment) =
                    reuse_published_shot(previous, &input.shooting_script_identity, shot, &ids)?
            {
                reused.push(id.to_owned());
                completed[index] = Some(CompletedShot { segment, raw: None });
                continue;
            }
            let selected = ids
                .iter()
                .map(|id| source_spans[span_order[id.as_str()]].clone())
                .collect::<Vec<_>>();
            let source_text = source_span_context_excerpt(&input.source.content, &selected)
                .map_err(AppError::InvalidArgument)?;
            let call = segment_plan_model_call(&model_context, &shots, index, &ids, &source_text)?;
            let mut validator = ShotValidator::new(shot, &ids);
            if let Some(raw) = host.prepare(index, call, &mut validator).await? {
                completed[index] = Some(validator.complete(raw)?);
                restored_count += 1;
            } else {
                pending.push((index, ids));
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
        for (position, (index, ids)) in pending.into_iter().enumerate() {
            let shot = shots[index].0;
            let id = shot.source_shot_id.as_str();
            let span = progress_span.split(position, pending_total);
            let mut validator = ShotValidator::new(shot, &ids);
            let raw = host
                .generate(index, span.start(), span.end(), &mut validator)
                .await?;
            let shot_output = validator.complete(raw)?;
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
            last_trace = host
                .save(
                    index,
                    json!({ VIDEO_SEGMENT_RECIPES_METADATA_KEY: recipes }),
                )
                .await?;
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
    shot: &VideoExecutionShotV3,
    source_span_ids: &[String],
) -> Result<Option<VideoSegmentPlanV2>, AppError> {
    let id = shot.source_shot_id.as_str();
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
        shot,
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

fn segment_plan_model_call(
    context: &SegmentPlanModelContext<'_>,
    shots: &[(&VideoExecutionShotV3, &Value)],
    index: usize,
    source_span_ids: &[String],
    source_text: &str,
) -> Result<VideoModelCall, AppError> {
    let input = context.input;
    let shot = shots[index].0;
    let user_context = prepare_segment_plan_user_context(
        input.project_id,
        context.rendered_rules.clone(),
        input.source.summary.as_deref(),
        &input.style,
        shot,
    )?;
    let reference_context = segment_plan_reference_context(shots, index);
    Ok(VideoModelCall {
        prompt_name: VIDEO_SEGMENT_PLAN_PROMPT_NAME.into(),
        variables: context.variables.clone(),
        context_manifest: build_video_context_packs(
            source_text,
            &[VideoContextPreviousOutput {
                pack_kind: "video_previous_output:shooting_script_projection",
                source_name: "chapter_shooting_script_video_projection",
                parsed_output: &reference_context,
            }],
            context.project_context.as_ref(),
            String::new(),
        )?,
        user_context,
        prompt_dependencies: vec![VIDEO_SEGMENT_PLAN_PROMPT_NAME.into()],
        fingerprint_extra: json!({"project_id": input.project_id, "source_shot_id": shot.source_shot_id,
            "shot_index": index + 1, "source_span_ids": source_span_ids, "total_shots": shots.len(),
            "expected_items": 1, "validation_contract": "segment_plan_per_shot_strict_v4"}),
        call_key: format!("{VIDEO_SEGMENT_PLAN_SHOT_PREFIX}{}", shot.source_shot_id),
        call_order: i32::try_from(index)
            .ok()
            .and_then(|index| index.checked_add(200))
            .ok_or_else(|| AppError::InvalidArgument("视频片段规划镜头序号超出 i32 范围".into()))?,
        temperature: 0.35,
        checkpoint_context: format!("视频分段规划 镜头 #{}", shot.source_shot_id),
    })
}

fn segment_plan_reference_context(
    shots: &[(&VideoExecutionShotV3, &Value)],
    index: usize,
) -> Value {
    let previous = index
        .checked_sub(1)
        .and_then(|index| shots.get(index))
        .map(|(shot, _)| {
            json!({
                "source_shot_id": shot.source_shot_id, "end_state": shot.end_state,
                "camera_end_state": shot.camera_end_state, "transition_out": shot.transition_out,
            })
        });
    let next = shots.get(index + 1).map(|(shot, _)| {
        json!({
            "source_shot_id": shot.source_shot_id, "start_state": shot.start_state,
            "camera_start_state": shot.camera_start_state, "transition_in": shot.transition_in,
        })
    });
    json!({"scene_context": shots[index].1, "surrounding_shots": {"previous_end": previous, "next_start": next}})
}

fn stage_outputs(
    shots: &[(&VideoExecutionShotV3, &Value)],
    completed: &[Option<CompletedShot>],
) -> Value {
    let outputs = shots
        .iter()
        .zip(completed)
        .filter_map(|((shot, _), output)| {
            let output = output.as_ref()?;
            let id = shot.source_shot_id.as_str();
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
    host.progress(SegmentPlanProgress {
        current,
        message,
        kind,
    })
    .await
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
