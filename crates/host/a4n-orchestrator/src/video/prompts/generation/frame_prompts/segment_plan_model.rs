use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap},
};

use a4n_domain::{
    source_spans::{SourceSpan, source_span_context_excerpt},
    video_prompt::PROMPT_TYPE_FRAME_SEGMENT_PLAN,
};
use a4n_error::AppError;
use a4n_llm_context::LlmContextManifest;
use a4n_prompt::rendering::PromptRenderer;
use a4n_video_contract::{
    VIDEO_SEGMENT_RECIPES_METADATA_KEY, VideoExecutionProjectionV3, VideoExecutionShotV3,
    VideoSegmentExecutionRecipeV1,
};
use a4n_video_host_contract::{
    preparation::{
        ValidateVideoSegmentPlanInput, VideoSegmentPlanShotSource, VideoSegmentPlanValidation,
    },
    segment_plan::{
        SegmentPlanHost, SegmentPlanHostReply, SegmentPlanHostRequest, SegmentPlanProgress,
        SegmentPlanProgressKind, SegmentPlanShotOutput, VIDEO_SEGMENT_PLAN_PROGRESS_MESSAGE,
        VIDEO_SEGMENT_PLAN_PROMPT_NAME, VIDEO_SEGMENT_PLAN_SHOT_PREFIX,
    },
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::{
    structured_llm::{ensure_checkpoint_parsed_output_matches, is_output_error},
    video::prompts::store::prepare_generation_trace,
};

use super::{
    ChapterVideoSourceContext, CompletedVideoLlmCheckpointInput, OrchestratorContext, ProgressSpan,
    RenderOrRestoreJsonWithValidationInput, RenderedVideoPromptTrace,
    VIDEO_PREVIOUS_OUTPUT_SHOOTING_SCRIPT, VideoContextManifestInput, VideoContextPreviousOutput,
    VideoPlanningPromptContext, VideoPromptChunk, VideoPromptProgress, VideoPromptStepProgress,
    build_segment_plan_for_shot_user, build_video_context_manifest, render_json_using,
    report_video_prompt_checkpoint, report_video_prompt_item_committed,
    report_video_prompt_progress, save_completed_video_llm_checkpoint, segment_plan_progress_spec,
    video_prompt_generation_trace, video_stage_fingerprint,
};

pub(super) struct SegmentPlanModelInput<'a, 'source> {
    pub service: &'a OrchestratorContext,
    pub prompt_renderer: &'a dyn PromptRenderer,
    pub project_id: i64,
    pub workflow_run_id: i64,
    pub source: ChapterVideoSourceContext<'source>,
    pub source_spans: &'a [SourceSpan],
    pub projection: &'a VideoExecutionProjectionV3,
    pub project_context: Option<&'a Value>,
    pub variables: &'a HashMap<String, Value>,
    pub style: &'a str,
    pub cancel_token: Option<&'a CancellationToken>,
}

pub(super) struct SegmentPlanModelHost<'a, 'source, 'progress, 'chunk> {
    input: SegmentPlanModelInput<'a, 'source>,
    shots: Vec<&'a VideoExecutionShotV3>,
    source_spans: HashMap<&'a str, &'a SourceSpan>,
    last_prepared: Option<usize>,
    pending: BTreeMap<usize, PendingShot>,
    generated: Option<GeneratedShot>,
    progress: Option<VideoPromptProgress<'progress>>,
    chunks: Option<VideoPromptChunk<'chunk>>,
}

struct PendingShot {
    source_span_ids: Vec<String>,
    call_key: String,
    context: String,
    manifest: LlmContextManifest,
    fingerprint: Value,
}

struct GeneratedShot {
    index: usize,
    call_key: String,
    call_order: i32,
    fingerprint: Value,
    trace: RenderedVideoPromptTrace,
    parsed: Value,
}

impl<'a, 'source, 'progress, 'chunk> SegmentPlanModelHost<'a, 'source, 'progress, 'chunk> {
    pub(super) fn new(
        input: SegmentPlanModelInput<'a, 'source>,
        progress: Option<VideoPromptProgress<'progress>>,
        chunks: Option<VideoPromptChunk<'chunk>>,
    ) -> Self {
        Self {
            shots: input.projection.shots().collect(),
            source_spans: input
                .source_spans
                .iter()
                .map(|span| (span.id.as_str(), span))
                .collect(),
            input,
            last_prepared: None,
            pending: BTreeMap::new(),
            generated: None,
            progress,
            chunks,
        }
    }

    async fn prepare(
        &mut self,
        index: usize,
        source_span_ids: Vec<String>,
        reference_context: Value,
    ) -> Result<SegmentPlanHostReply, AppError> {
        if self.last_prepared.is_some_and(|last| last >= index) || self.generated.is_some() {
            return Err(unexpected_request());
        }
        let shot = self
            .shots
            .get(index)
            .copied()
            .ok_or_else(unexpected_request)?;
        self.last_prepared = Some(index);

        let input = &self.input;
        let shot_source_spans = source_span_ids
            .iter()
            .map(|id| {
                self.source_spans
                    .get(id.as_str())
                    .map(|span| (*span).clone())
                    .ok_or_else(unexpected_request)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let context = format!("视频分段规划 镜头 #{}", shot.source_shot_id);
        let user_content = build_segment_plan_for_shot_user(
            VideoPlanningPromptContext {
                preparation: input.service.video_preparation.as_ref(),
                prompt_renderer: input.prompt_renderer,
                project_id: input.project_id,
                chapter_summary: input.source.summary,
                style: input.style,
            },
            shot,
        )
        .await?;
        let source_text = source_span_context_excerpt(input.source.content, &shot_source_spans)
            .map_err(AppError::InvalidArgument)?;
        let scoped_source = ChapterVideoSourceContext {
            content: &source_text,
            ..input.source
        };
        let manifest = build_video_context_manifest(VideoContextManifestInput {
            prompt_renderer: input.prompt_renderer,
            project_id: input.project_id,
            variables: input.variables,
            source: &scoped_source,
            prompt_names: &[VIDEO_SEGMENT_PLAN_PROMPT_NAME],
            previous_outputs: &[VideoContextPreviousOutput {
                pack_kind: VIDEO_PREVIOUS_OUTPUT_SHOOTING_SCRIPT,
                source_name: "chapter_shooting_script_video_projection",
                parsed_output: &reference_context,
            }],
            project_context: input.project_context,
            dynamic_user_content: user_content,
        })
        .await?;
        let call_key = format!("{VIDEO_SEGMENT_PLAN_SHOT_PREFIX}{}", shot.source_shot_id);
        let fingerprint = video_stage_fingerprint(
            VIDEO_SEGMENT_PLAN_PROMPT_NAME,
            &manifest,
            json!({
                "project_id": input.project_id,
                "source_shot_id": shot.source_shot_id,
                "shot_index": index + 1,
                "source_span_ids": source_span_ids,
                "total_shots": self.shots.len(),
                "expected_items": 1,
                "validation_contract": "segment_plan_per_shot_strict_v4",
            }),
        );
        if let Some(checkpoint) = input
            .service
            .load_completed_llm_call_checkpoint(input.workflow_run_id, &call_key, &fingerprint)
            .await?
        {
            let raw = checkpoint.response_content;
            let restored = input
                .service
                .video_preparation
                .validate_video_segment_plan(segment_plan_shot_input(
                    input.project_id,
                    shot,
                    &source_span_ids,
                    raw.as_str().into(),
                ))
                .await;
            let restored = match restored {
                Err(error) if !is_output_error(&error) => return Err(error),
                other => other.and_then(|segments| {
                    ensure_checkpoint_parsed_output_matches(
                        &checkpoint.parsed_output,
                        &serde_json::to_value(&segments)?,
                        &context,
                    )?;
                    Ok(segments)
                }),
            };
            let segments = input
                .service
                .validate_llm_call_output(input.workflow_run_id, &call_key, &fingerprint, restored)
                .await?;
            return Ok(SegmentPlanHostReply::Prepared(Some(
                SegmentPlanShotOutput { segments, raw },
            )));
        }
        self.pending.insert(
            index,
            PendingShot {
                source_span_ids,
                call_key,
                context,
                manifest,
                fingerprint,
            },
        );
        Ok(SegmentPlanHostReply::Prepared(None))
    }

    async fn generate(
        &mut self,
        index: usize,
        start: u32,
        end: u32,
    ) -> Result<SegmentPlanHostReply, AppError> {
        if self.generated.is_some() || start > end || end > 100 {
            return Err(unexpected_request());
        }
        let Some((expected, pending)) = self.pending.pop_first() else {
            return Err(unexpected_request());
        };
        if expected != index {
            return Err(unexpected_request());
        }
        let PendingShot {
            source_span_ids,
            call_key,
            context,
            manifest,
            fingerprint,
        } = pending;
        let input = &self.input;
        let shot = self.shots[index];
        let call_order = i32::try_from(index)
            .ok()
            .and_then(|index| index.checked_add(200))
            .ok_or_else(|| AppError::InvalidArgument("视频片段规划镜头序号超出 i32 范围".into()))?;
        let (trace, segments) = render_json_using(
            RenderOrRestoreJsonWithValidationInput {
                service: input.service,
                workflow_run_id: input.workflow_run_id,
                call_key: call_key.clone(),
                call_order,
                input_fingerprint_json: fingerprint.clone(),
                prompt_renderer: input.prompt_renderer,
                prompt_name: VIDEO_SEGMENT_PLAN_PROMPT_NAME,
                project_id: input.project_id,
                variables: input.variables,
                context_manifest: manifest,
                temperature: 0.35,
                cancel_token: input.cancel_token,
                step: VideoPromptStepProgress::new(start, 100, VIDEO_SEGMENT_PLAN_PROGRESS_MESSAGE)
                    .with_span(ProgressSpan::new(start, end)),
                progress: &mut self.progress,
                chunks: &mut self.chunks,
                structured_progress: Some(segment_plan_progress_spec()),
                checkpoint_context: &context,
            },
            |raw| {
                input.service.video_preparation.validate_video_segment_plan(
                    segment_plan_shot_input(
                        input.project_id,
                        shot,
                        &source_span_ids,
                        Cow::Owned(raw.to_string()),
                    ),
                )
            },
        )
        .await?;
        let raw = trace.response_text.clone();
        self.generated = Some(GeneratedShot {
            index,
            call_key,
            call_order,
            fingerprint,
            trace,
            parsed: serde_json::to_value(&segments)?,
        });
        Ok(SegmentPlanHostReply::Generated(SegmentPlanShotOutput {
            segments,
            raw,
        }))
    }

    async fn save(
        &mut self,
        index: usize,
        recipes: &[VideoSegmentExecutionRecipeV1],
    ) -> Result<SegmentPlanHostReply, AppError> {
        let Some(generated) = self
            .generated
            .take()
            .filter(|generated| generated.index == index)
        else {
            return Err(unexpected_request());
        };
        let input = &self.input;
        save_completed_video_llm_checkpoint(CompletedVideoLlmCheckpointInput {
            service: input.service,
            workflow_run_id: input.workflow_run_id,
            step_key: generated.call_key,
            step_order: generated.call_order,
            input_fingerprint_json: generated.fingerprint,
            trace: &generated.trace,
            parsed_output: generated.parsed,
            artifacts_json: Some(json!({ VIDEO_SEGMENT_RECIPES_METADATA_KEY: recipes })),
        })
        .await?;
        let trace = if self.pending.is_empty() {
            Some(prepare_generation_trace(video_prompt_generation_trace(
                generated.trace,
                Some(input.workflow_run_id),
            ))?)
        } else {
            None
        };
        Ok(SegmentPlanHostReply::Saved(trace))
    }

    fn report(&mut self, update: SegmentPlanProgress) -> Result<SegmentPlanHostReply, AppError> {
        let SegmentPlanProgress {
            current,
            message,
            kind,
        } = update;
        match kind {
            SegmentPlanProgressKind::Progress => {}
            SegmentPlanProgressKind::Restored {
                item_index,
                item_total,
                draft_text,
            } => {
                report_video_prompt_checkpoint(
                    &mut self.progress,
                    current,
                    100,
                    "video_segment_plan.recovered",
                    item_index,
                    item_total,
                    draft_text,
                    &message,
                )?;
            }
            SegmentPlanProgressKind::Published {
                source_shot_id,
                item_position,
                item_total,
                draft_text,
            } => {
                let published = format!("视频片段规划镜头 #{source_shot_id} 已发布");
                report_video_prompt_checkpoint(
                    &mut self.progress,
                    current,
                    100,
                    format!("{VIDEO_SEGMENT_PLAN_SHOT_PREFIX}{source_shot_id}"),
                    item_position,
                    item_total,
                    draft_text,
                    &published,
                )?;
                report_video_prompt_item_committed(
                    &mut self.progress,
                    current,
                    100,
                    PROMPT_TYPE_FRAME_SEGMENT_PLAN,
                    0,
                    item_position,
                    item_total,
                    &published,
                )?;
            }
        }
        report_video_prompt_progress(&mut self.progress, current, 100, &message)?;
        Ok(SegmentPlanHostReply::ProgressAcknowledged)
    }
}

#[async_trait::async_trait]
impl SegmentPlanHost for SegmentPlanModelHost<'_, '_, '_, '_> {
    async fn step(
        &mut self,
        request: SegmentPlanHostRequest<'_>,
    ) -> Result<SegmentPlanHostReply, AppError> {
        if self
            .input
            .cancel_token
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(AppError::Cancelled);
        }
        let reply = match request {
            SegmentPlanHostRequest::Prepare {
                index,
                source_span_ids,
                reference_context,
            } => {
                self.prepare(index, source_span_ids, reference_context)
                    .await?
            }
            SegmentPlanHostRequest::Generate {
                index,
                progress_start,
                progress_end,
            } => self.generate(index, progress_start, progress_end).await?,
            SegmentPlanHostRequest::Save { index, recipes } => self.save(index, &recipes).await?,
            SegmentPlanHostRequest::Progress(update) => self.report(update)?,
        };
        if self
            .input
            .cancel_token
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(AppError::Cancelled);
        }
        Ok(reply)
    }
}

fn segment_plan_shot_input<'a>(
    project_id: i64,
    shot: &'a VideoExecutionShotV3,
    source_span_ids: &[String],
    output: Cow<'a, str>,
) -> ValidateVideoSegmentPlanInput<'a> {
    ValidateVideoSegmentPlanInput {
        project_id,
        validation: VideoSegmentPlanValidation::Shot {
            shot: shot.into(),
            source_span_ids: source_span_ids.to_vec(),
            source: VideoSegmentPlanShotSource::Generated { output },
        },
    }
}

fn unexpected_request() -> AppError {
    AppError::ConfigError("Video Worker 请求了无效的片段规划模型调用".into())
}

#[cfg(test)]
mod tests;
