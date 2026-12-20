use std::collections::BTreeMap;

use a4n_domain::video_prompt::{
    PROMPT_TYPE_FRAME_SEGMENT_PLAN, PreparedVideoPromptGenerationTrace,
};
use a4n_error::AppError;
use a4n_prompt::rendering::PromptRenderer;
use a4n_video_host_contract::{
    model_call::{VideoModelCall, VideoModelValidator},
    segment_plan::{
        SegmentPlanHost, SegmentPlanProgress, SegmentPlanProgressKind,
        VIDEO_SEGMENT_PLAN_PROGRESS_MESSAGE, VIDEO_SEGMENT_PLAN_PROMPT_NAME,
        VIDEO_SEGMENT_PLAN_SHOT_PREFIX,
    },
};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::{
    structured_llm::{ensure_checkpoint_parsed_output_matches, is_output_error},
    video::prompts::store::prepare_generation_trace,
};

use super::{
    CompletedVideoLlmCheckpointInput, OrchestratorContext, PreparedVideoModelCall, ProgressSpan,
    RenderOrRestoreJsonWithValidationInput, RenderedVideoPromptTrace, VideoPromptChunk,
    VideoPromptProgress, VideoPromptStepProgress, prepare_worker_model_call, render_json_using,
    report_video_prompt_checkpoint, report_video_prompt_item_committed,
    report_video_prompt_progress, save_completed_video_llm_checkpoint, segment_plan_progress_spec,
    video_prompt_generation_trace,
};

pub(super) struct SegmentPlanModelInput<'a> {
    pub service: &'a OrchestratorContext,
    pub prompt_renderer: &'a dyn PromptRenderer,
    pub project_id: i64,
    pub workflow_run_id: i64,
    pub shot_ids: Vec<&'a str>,
    pub cancel_token: Option<&'a CancellationToken>,
}

pub(super) struct SegmentPlanModelHost<'a, 'progress, 'chunk> {
    input: SegmentPlanModelInput<'a>,
    last_prepared: Option<usize>,
    pending: BTreeMap<usize, PreparedVideoModelCall>,
    generated: Option<GeneratedShot>,
    progress: Option<VideoPromptProgress<'progress>>,
    chunks: Option<VideoPromptChunk<'chunk>>,
}

struct GeneratedShot {
    index: usize,
    call_key: String,
    call_order: i32,
    fingerprint: Value,
    trace: RenderedVideoPromptTrace,
    parsed: Value,
}

impl<'a, 'progress, 'chunk> SegmentPlanModelHost<'a, 'progress, 'chunk> {
    pub(super) fn new(
        input: SegmentPlanModelInput<'a>,
        progress: Option<VideoPromptProgress<'progress>>,
        chunks: Option<VideoPromptChunk<'chunk>>,
    ) -> Self {
        Self {
            input,
            last_prepared: None,
            pending: BTreeMap::new(),
            generated: None,
            progress,
            chunks,
        }
    }

    fn ensure_live(&self) -> Result<(), AppError> {
        if self
            .input
            .cancel_token
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(AppError::Cancelled);
        }
        Ok(())
    }
}

#[async_trait::async_trait]
impl SegmentPlanHost for SegmentPlanModelHost<'_, '_, '_> {
    async fn render_rules(&mut self) -> Result<String, AppError> {
        self.ensure_live()?;
        self.input
            .prompt_renderer
            .render_prompt_for_call(
                crate::video::prompts::context::VIDEO_CONTEXT_BUILDER_ASSEMBLY_CALL_KEY,
                "chapter_video_builder_rules",
                &Default::default(),
                Some(self.input.project_id),
            )
            .await
    }

    async fn prepare(
        &mut self,
        index: usize,
        call: VideoModelCall,
        validator: &mut dyn VideoModelValidator,
    ) -> Result<Option<String>, AppError> {
        self.ensure_live()?;
        let shot_id = self
            .input
            .shot_ids
            .get(index)
            .ok_or_else(unexpected_request)?;
        if self.last_prepared.is_some_and(|last| last >= index)
            || self.generated.is_some()
            || call.prompt_name != VIDEO_SEGMENT_PLAN_PROMPT_NAME
            || call.call_key != format!("{VIDEO_SEGMENT_PLAN_SHOT_PREFIX}{shot_id}")
        {
            return Err(unexpected_request());
        }
        self.last_prepared = Some(index);
        let input = &self.input;
        let prepared =
            prepare_worker_model_call(input.prompt_renderer, input.project_id, call).await?;
        if let Some(checkpoint) = input
            .service
            .load_timing_compatible_llm_call_checkpoint(
                input.workflow_run_id,
                &prepared.call_key,
                &prepared.fingerprint,
            )
            .await?
        {
            let raw = checkpoint.response_content;
            let restored = validator.validate(&raw).await;
            let restored = match restored {
                Err(error) if !is_output_error(&error) => return Err(error),
                other => other.and_then(|parsed| {
                    ensure_checkpoint_parsed_output_matches(
                        &checkpoint.parsed_output,
                        &parsed,
                        &prepared.checkpoint_context,
                    )?;
                    Ok(())
                }),
            };
            input
                .service
                .validate_llm_call_output(
                    input.workflow_run_id,
                    &prepared.call_key,
                    &prepared.fingerprint,
                    restored,
                )
                .await?;
            self.ensure_live()?;
            return Ok(Some(raw));
        }
        self.pending.insert(index, prepared);
        self.ensure_live()?;
        Ok(None)
    }

    async fn generate(
        &mut self,
        index: usize,
        start: u32,
        end: u32,
        validator: &mut dyn VideoModelValidator,
    ) -> Result<String, AppError> {
        self.ensure_live()?;
        if self.generated.is_some() || start > end || end > 100 {
            return Err(unexpected_request());
        }
        let Some((expected, pending)) = self.pending.pop_first() else {
            return Err(unexpected_request());
        };
        if expected != index {
            return Err(unexpected_request());
        }
        let PreparedVideoModelCall {
            prompt_name,
            variables,
            call_key,
            call_order,
            temperature,
            checkpoint_context,
            context_manifest,
            fingerprint,
        } = pending;
        let input = &self.input;
        let (trace, parsed) = render_json_using(
            RenderOrRestoreJsonWithValidationInput {
                service: input.service,
                workflow_run_id: input.workflow_run_id,
                call_key: call_key.clone(),
                call_order,
                input_fingerprint_json: fingerprint.clone(),
                prompt_renderer: input.prompt_renderer,
                prompt_name: &prompt_name,
                project_id: input.project_id,
                variables: &variables,
                context_manifest,
                temperature,
                cancel_token: input.cancel_token,
                step: VideoPromptStepProgress::new(start, 100, VIDEO_SEGMENT_PLAN_PROGRESS_MESSAGE)
                    .with_span(ProgressSpan::new(start, end)),
                progress: &mut self.progress,
                chunks: &mut self.chunks,
                structured_progress: Some(segment_plan_progress_spec()),
                checkpoint_context: &checkpoint_context,
            },
            validator,
            false,
        )
        .await?;
        let raw = trace.response_text.clone();
        self.generated = Some(GeneratedShot {
            index,
            call_key,
            call_order,
            fingerprint,
            trace,
            parsed,
        });
        self.ensure_live()?;
        Ok(raw)
    }

    async fn save(
        &mut self,
        index: usize,
        artifacts: Value,
    ) -> Result<Option<PreparedVideoPromptGenerationTrace>, AppError> {
        self.ensure_live()?;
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
            artifacts_json: Some(artifacts),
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
        self.ensure_live()?;
        Ok(trace)
    }

    async fn progress(&mut self, update: SegmentPlanProgress) -> Result<(), AppError> {
        self.ensure_live()?;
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
        self.ensure_live()
    }
}

fn unexpected_request() -> AppError {
    AppError::ConfigError("Video Worker 请求了无效的片段规划模型调用".into())
}

#[cfg(test)]
mod tests;
