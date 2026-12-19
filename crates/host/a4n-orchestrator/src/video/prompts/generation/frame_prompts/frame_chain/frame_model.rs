use std::{borrow::Cow, collections::HashMap};

use a4n_db::workflow;
use a4n_domain::video_prompt::{ChapterVideoPromptRecord, PreparedVideoPromptGenerationTrace};
use a4n_error::AppError;
use a4n_prompt::rendering::PromptRenderer;
use a4n_video_host_contract::{
    frame_generation::{
        FramePromptHost, FramePromptKind, FramePromptModelRequest, FramePromptProgress,
        GenerateFramePromptInput,
    },
    model_call::VideoModelValidator,
};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::video::{
    ChapterVideoPromptOptions, ChapterVideoSourceContext, OrchestratorContext, VideoPromptChunk,
    VideoPromptProgress,
    prompts::{
        context::{VIDEO_CONTEXT_BUILDER_ASSEMBLY_CALL_KEY, video_source_metadata},
        generation::{ProgressSpan, VideoPromptStepProgress},
    },
};
use crate::workflow::workflow_checkpoint_contract_app_error;

use super::super::{
    WorkerModelExecution, frame_prompt_progress_spec, render_or_restore_worker_model,
    report_video_prompt_item_committed, report_video_prompt_progress,
};

pub(super) struct FrameModelHost<'a, 'source, 'progress, 'chunk> {
    pub service: &'a OrchestratorContext,
    pub project_id: i64,
    pub chapter_id: i64,
    pub source: ChapterVideoSourceContext<'source>,
    pub prompt_renderer: &'a dyn PromptRenderer,
    pub variables: &'a HashMap<String, Value>,
    pub options: &'a ChapterVideoPromptOptions,
    pub kind: FramePromptKind,
    pub cancel_token: Option<&'a CancellationToken>,
    pub progress: Option<VideoPromptProgress<'progress>>,
    pub chunks: Option<VideoPromptChunk<'chunk>>,
}

impl FrameModelHost<'_, '_, '_, '_> {
    pub(super) async fn run(
        mut self,
        user_id: i64,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
        let target = self
            .options
            .target_shot_number
            .ok_or_else(|| AppError::InvalidArgument("帧提示词生成缺少目标片段".to_string()))?;
        let workflow_run_id = workflow::required_llm_call_workflow_run_id(
            self.options.workflow_run_id,
            &self.kind.call_key(*self.kind.frame_numbers(target).start()),
        )
        .map_err(workflow_checkpoint_contract_app_error)?;
        let rendered_rules = self
            .prompt_renderer
            .render_prompt_for_call(
                VIDEO_CONTEXT_BUILDER_ASSEMBLY_CALL_KEY,
                "chapter_video_builder_rules",
                &Default::default(),
                Some(self.project_id),
            )
            .await?;
        self.service
            .video_preparation
            .generate_frame_prompt(
                user_id,
                GenerateFramePromptInput {
                    project_id: self.project_id,
                    chapter_id: self.chapter_id,
                    workflow_run_id,
                    source: self.source.into(),
                    kind: self.kind,
                    target_segment_number: target,
                    reference_image_ids: self.options.reference_image_ids.as_slice().into(),
                    video_library_image_ids: self.options.video_library_image_ids.as_slice().into(),
                    style: self.options.style.as_str().into(),
                    variables: Cow::Borrowed(self.variables),
                    prompt_output_language: self.options.prompt_output_language.as_str().into(),
                    aspect_ratio: self.options.aspect_ratio.as_str().into(),
                    duration_secs: self.options.duration_secs,
                    source_metadata: Cow::Owned(video_source_metadata(&self.source)),
                    rendered_rules,
                    regenerate_existing: self.options.regenerate_existing,
                    prompt_batch_size: self.options.prompt_batch_size,
                },
                &mut self,
            )
            .await
    }

    fn frame_span(&self, frame_number: i32) -> ProgressSpan {
        let span = ProgressSpan::new(60, 90);
        if self.kind == FramePromptKind::Boundary {
            span.split((frame_number - 1) as usize, 2)
        } else {
            span
        }
    }
}

#[async_trait::async_trait]
impl FramePromptHost for FrameModelHost<'_, '_, '_, '_> {
    async fn model(
        &mut self,
        request: FramePromptModelRequest<'_>,
        validator: &mut dyn VideoModelValidator,
    ) -> Result<PreparedVideoPromptGenerationTrace, AppError> {
        if self
            .cancel_token
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(AppError::Cancelled);
        }
        let FramePromptModelRequest {
            frame_number,
            segment_number,
            duration_secs,
            call,
            message,
            ..
        } = request;
        let options = self.options;
        if options.target_shot_number != Some(segment_number)
            || options.duration_secs != duration_secs
            || call.prompt_name != self.kind.prompt_name()
            || call.call_key != self.kind.call_key(frame_number)
        {
            return Err(AppError::Forbidden(
                "帧提示词模型请求与当前工作流不匹配".into(),
            ));
        }
        let workflow_run_id =
            workflow::required_llm_call_workflow_run_id(options.workflow_run_id, &call.call_key)
                .map_err(workflow_checkpoint_contract_app_error)?;
        let label = match self.kind {
            FramePromptKind::FirstFrame => "首帧",
            FramePromptKind::Storyboard => "分镜",
            FramePromptKind::Boundary => "边界帧",
        };
        let span = self.frame_span(frame_number);
        render_or_restore_worker_model(
            WorkerModelExecution {
                service: self.service,
                workflow_run_id,
                prompt_renderer: self.prompt_renderer,
                project_id: self.project_id,
                cancel_token: self.cancel_token,
                step: VideoPromptStepProgress::new(span.start(), 100, &message).with_span(span),
                progress: &mut self.progress,
                chunks: &mut self.chunks,
                structured_progress: Some(frame_prompt_progress_spec(label, Some(1))),
            },
            call,
            validator,
        )
        .await
    }

    async fn progress(&mut self, update: FramePromptProgress) -> Result<(), AppError> {
        match update {
            FramePromptProgress::Progress { current, message } => {
                report_video_prompt_progress(&mut self.progress, current, 100, &message)
            }
            FramePromptProgress::Committed {
                frame_number,
                message,
            } => {
                let current = self.frame_span(frame_number).end();
                let (position, count) = if self.kind == FramePromptKind::Boundary {
                    (frame_number as usize, 2)
                } else {
                    (1, 1)
                };
                report_video_prompt_item_committed(
                    &mut self.progress,
                    current,
                    100,
                    self.kind.prompt_type(),
                    frame_number,
                    position,
                    count,
                    &message,
                )
            }
        }
    }
}
