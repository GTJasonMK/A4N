use std::{borrow::Cow, collections::HashMap};

use a4n_db::workflow;
use a4n_domain::source_spans::source_spans_for_content;
use a4n_domain::video_prompt::ChapterVideoPromptRecord;
use a4n_error::AppError;
use a4n_prompt::rendering::PromptRenderer;
use a4n_video_host_contract::{
    frame_generation::{
        FramePromptHost, FramePromptKind, FramePromptModelOutput, FramePromptModelRequest,
        FramePromptProgress, GenerateFramePromptInput, frame_reference_image_ids,
    },
    preparation::PreparedVideoPromptMaterials,
    prompt_output::{FramePromptOutputKind, VideoFramePromptDefaults},
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::video::{
    ChapterVideoPromptOptions, ChapterVideoSourceContext, OrchestratorContext, VideoPromptChunk,
    VideoPromptProgress,
    prompts::{
        context::{
            VIDEO_CONTEXT_BUILDER_ASSEMBLY_CALL_KEY, VideoContextManifestInput,
            build_video_context_manifest, render_strict_json_user_prompt, video_source_metadata,
        },
        generation::{ProgressSpan, VideoPromptStepProgress},
        store::prepare_generation_trace,
    },
};
use crate::workflow::workflow_checkpoint_contract_app_error;

use super::super::checkpoint::select_source_spans;
use super::super::prepared::video_prompt_variables;
use super::super::{
    RenderOrRestoreJsonWithValidationInput, available_video_image_ids, frame_prompt_progress_spec,
    render_or_restore_frame_prompt, report_video_prompt_item_committed,
    report_video_prompt_progress, video_prompt_generation_trace, video_stage_fingerprint,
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
            &self.call_key(*self.kind.frame_numbers(target).start()),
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
                    prompt_output_language: self.options.prompt_output_language.as_str().into(),
                    aspect_ratio: self.options.aspect_ratio.as_str().into(),
                    source_metadata: Cow::Owned(video_source_metadata(&self.source)),
                    rendered_rules,
                    regenerate_existing: self.options.regenerate_existing,
                    prompt_batch_size: self.options.prompt_batch_size,
                },
                &mut self,
            )
            .await
    }

    fn call_key(&self, frame_number: i32) -> String {
        let name = self.kind.prompt_name();
        match self.kind {
            FramePromptKind::FirstFrame => format!("{name}:batch:first_frame"),
            FramePromptKind::Storyboard | FramePromptKind::Boundary => {
                format!("{name}:frame:{frame_number}")
            }
        }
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
        materials: &PreparedVideoPromptMaterials,
    ) -> Result<FramePromptModelOutput, AppError> {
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
            aspect_ratio,
            source_span_ids,
            previous_frame_image_id,
            context,
            message,
        } = request;
        let options = self.options;
        if options.target_shot_number != Some(segment_number)
            || options.duration_secs != duration_secs
        {
            return Err(AppError::Forbidden(
                "帧提示词模型请求与当前工作流不匹配".into(),
            ));
        }
        let prompt_name = self.kind.prompt_name();
        let frame_user =
            render_strict_json_user_prompt(self.prompt_renderer, self.project_id, context).await?;
        let spans = source_spans_for_content(
            self.chapter_id,
            materials.chapter_number,
            self.source.content,
        );
        let ids = source_span_ids.iter().map(String::as_str).collect();
        let selected_spans = select_source_spans(&spans, &ids)?;
        let source_text = a4n_domain::source_spans::source_span_context_excerpt(
            self.source.content,
            &selected_spans,
        )
        .map_err(AppError::InvalidArgument)?;
        let scoped_source = ChapterVideoSourceContext {
            content: &source_text,
            ..self.source
        };
        let variables = video_prompt_variables(
            self.variables,
            options,
            &json!(options.reference_image_ids),
            &materials.available_assets,
        );
        let manifest = build_video_context_manifest(VideoContextManifestInput {
            prompt_renderer: self.prompt_renderer,
            project_id: self.project_id,
            variables: &variables,
            source: &scoped_source,
            prompt_names: &["chapter_video_segment_plan", prompt_name],
            previous_outputs: &[],
            project_context: materials.project_context.as_ref(),
            dynamic_user_content: frame_user,
        })
        .await?;
        let call_key = self.call_key(frame_number);
        let workflow_run_id =
            workflow::required_llm_call_workflow_run_id(options.workflow_run_id, &call_key)
                .map_err(workflow_checkpoint_contract_app_error)?;
        let mut fingerprint_extra = json!({
                "project_id": self.project_id,
                "chapter_id": self.chapter_id,
                "source_span_ids": selected_spans.iter().map(|span| &span.id).collect::<Vec<_>>(),
                "frame_prompt_type": self.kind.prompt_type(),
        });
        let (output_kind, call_order, label, checkpoint_context) = match self.kind {
            FramePromptKind::FirstFrame => {
                fingerprint_extra["expected_frame_count"] = json!(1);
                (
                    FramePromptOutputKind::FirstFrame,
                    300,
                    "首帧",
                    "首帧提示词断点",
                )
            }
            FramePromptKind::Storyboard => {
                fingerprint_extra["frame_number"] = json!(frame_number);
                let order = 300_i32.checked_add(frame_number).ok_or_else(|| {
                    AppError::InvalidArgument("分镜提示词编号超过调用顺序范围".into())
                })?;
                (
                    FramePromptOutputKind::Storyboard {
                        style: options.style.as_str().into(),
                        required_aspect_ratio: aspect_ratio,
                    },
                    order,
                    "分镜",
                    "分镜提示词断点",
                )
            }
            FramePromptKind::Boundary => {
                fingerprint_extra["frame_number"] = json!(frame_number);
                (
                    FramePromptOutputKind::Boundary {
                        style: options.style.as_str().into(),
                        required_aspect_ratios: vec![aspect_ratio],
                        previous_frame_image_id,
                    },
                    300 + frame_number,
                    "边界帧",
                    "边界帧提示词断点",
                )
            }
        };
        let fingerprint = video_stage_fingerprint(prompt_name, &manifest, fingerprint_extra);
        let mut allowed_reference_ids =
            available_video_image_ids(&materials.available_assets, &options.reference_image_ids)?;
        allowed_reference_ids.extend(previous_frame_image_id);
        let span = self.frame_span(frame_number);
        let (trace, frame) = render_or_restore_frame_prompt(
            RenderOrRestoreJsonWithValidationInput {
                service: self.service,
                workflow_run_id,
                call_key,
                call_order,
                input_fingerprint_json: fingerprint,
                prompt_renderer: self.prompt_renderer,
                prompt_name,
                project_id: self.project_id,
                variables: &variables,
                context_manifest: manifest,
                temperature: 0.45,
                cancel_token: self.cancel_token,
                step: VideoPromptStepProgress::new(span.start(), 100, &message).with_span(span),
                progress: &mut self.progress,
                chunks: &mut self.chunks,
                structured_progress: Some(frame_prompt_progress_spec(label, Some(1))),
                checkpoint_context,
            },
            output_kind,
            VideoFramePromptDefaults {
                frame_number,
                duration_secs,
                aspect_ratio: options.aspect_ratio.as_str().into(),
                segment_numbers: vec![segment_number],
                reference_image_ids: frame_reference_image_ids(
                    &options.reference_image_ids,
                    previous_frame_image_id,
                ),
            },
            &allowed_reference_ids,
            options.prompt_output_language,
        )
        .await?;
        if self
            .cancel_token
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(AppError::Cancelled);
        }
        let trace =
            prepare_generation_trace(video_prompt_generation_trace(trace, Some(workflow_run_id)))?;
        Ok(FramePromptModelOutput { frame, trace })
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
