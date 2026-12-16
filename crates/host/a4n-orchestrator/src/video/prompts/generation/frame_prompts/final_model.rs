use std::{borrow::Cow, collections::HashMap};

use a4n_db::workflow;
use a4n_domain::{
    source_spans::{source_span_context_excerpt, source_spans_for_content},
    video_prompt::ChapterVideoPromptRecord,
};
use a4n_video_contract::{VideoSegmentExecutionRecipeV1, VideoSegmentGuidanceModeV1};
use a4n_video_host_contract::{
    final_prompt::{
        FinalVideoPromptHost, FinalVideoPromptModelOutput, FinalVideoPromptModelRequest,
        GenerateFinalVideoPromptInput,
    },
    prompt_context::FinalPromptMode,
    prompt_output::{
        FinalVideoPromptKind, GeneratedVideoPromptShot, ValidateVideoPromptOutputInput,
        VideoPromptOutputValidation,
    },
};
use serde_json::json;

use crate::video::prompts::{
    context::{VIDEO_CONTEXT_BUILDER_ASSEMBLY_CALL_KEY, render_strict_json_user_prompt},
    store::prepare_generation_trace,
};
use crate::workflow::workflow_checkpoint_contract_app_error;

use super::{
    AppError, ChapterVideoPromptStageInput, ChapterVideoSourceContext, OrchestratorContext,
    ProgressSpan, RenderOrRestoreJsonWithValidationInput, VideoPromptChunk, VideoPromptProgress,
    VideoPromptStepProgress, available_video_image_ids, build_final_video_context_manifest,
    checkpoint::source_spans_for_segments, prepared::video_prompt_variables,
    render_or_restore_json_using, report_video_prompt_progress, validate_prompt_options,
    video_prompt_generation_trace, video_prompt_progress_spec, video_source_metadata,
    video_stage_fingerprint,
};

impl OrchestratorContext {
    pub(in crate::video) async fn generate_chapter_video_prompts_for_mode(
        &self,
        input: ChapterVideoPromptStageInput<'_, '_>,
        chunks: Option<VideoPromptChunk<'_>>,
        mut progress: Option<VideoPromptProgress<'_>>,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
        let options = validate_prompt_options(input.options.clone())?;
        let recipe = options
            .segment_recipe
            .as_ref()
            .ok_or_else(|| AppError::InvalidArgument("片段执行缺少 segment_recipe".into()))?;
        let plan_id = options.segment_plan_prompt_id.ok_or_else(|| {
            AppError::InvalidArgument("片段执行缺少 segment_plan_prompt_id".into())
        })?;
        let mode = FinalPromptMode::from_workflow(recipe.workflow_mode)?;
        if input.workflow_mode != recipe.workflow_mode.as_str()
            || options.target_shot_number != Some(recipe.segment_number)
        {
            return Err(AppError::InvalidArgument(
                "最终视频提示词与目标执行方案不一致".into(),
            ));
        }
        let call_key = format!(
            "{}:shot:{}:draft",
            mode.prompt_name(),
            recipe.segment_number
        );
        let run_id =
            workflow::required_llm_call_workflow_run_id(options.workflow_run_id, &call_key)
                .map_err(workflow_checkpoint_contract_app_error)?;
        let rules = input
            .prompt_renderer
            .render_prompt_for_call(
                VIDEO_CONTEXT_BUILDER_ASSEMBLY_CALL_KEY,
                "chapter_video_builder_rules",
                &HashMap::new(),
                Some(input.project_id),
            )
            .await?;
        report_video_prompt_progress(&mut progress, 20, 100, "正在准备目标片段素材")?;
        let source_metadata = video_source_metadata(&input.source);
        let args = GenerateFinalVideoPromptInput {
            project_id: input.project_id,
            chapter_id: input.chapter_id,
            workflow_run_id: run_id,
            segment_plan_prompt_id: plan_id,
            source: input.source.into(),
            source_metadata: Cow::Borrowed(&source_metadata),
            recipe: Cow::Borrowed(recipe),
            rendered_rules: rules,
            regenerate_existing: options.regenerate_existing,
        };
        let mut host = FinalModelHost {
            service: self,
            input,
            mode,
            options: &options,
            recipe,
            run_id,
            call_key,
            chunks,
            progress,
        };
        let row = self
            .video_preparation
            .generate_final_video_prompt(host.input.user_id, args, &mut host)
            .await?;
        report_video_prompt_progress(&mut host.progress, 100, 100, "视频提示词记录已更新")?;
        Ok(vec![row])
    }
}

struct FinalModelHost<'a, 'source, 'progress, 'chunk> {
    service: &'a OrchestratorContext,
    input: ChapterVideoPromptStageInput<'a, 'source>,
    mode: FinalPromptMode,
    options: &'a super::ChapterVideoPromptOptions,
    recipe: &'a VideoSegmentExecutionRecipeV1,
    run_id: i64,
    call_key: String,
    progress: Option<VideoPromptProgress<'progress>>,
    chunks: Option<VideoPromptChunk<'chunk>>,
}

#[async_trait::async_trait]
impl FinalVideoPromptHost for FinalModelHost<'_, '_, '_, '_> {
    async fn model(
        &mut self,
        request: FinalVideoPromptModelRequest<'_>,
    ) -> Result<FinalVideoPromptModelOutput, AppError> {
        let input = &self.input;
        let options = self.options;
        let project_id = input.project_id;
        let prompt_name = self.mode.prompt_name();
        let segment = &request.segment;
        let shot_number = segment.segment_number;
        let prompt_user =
            render_strict_json_user_prompt(input.prompt_renderer, project_id, request.context)
                .await?;
        let mut variables = video_prompt_variables(
            input.variables,
            options,
            &json!(segment.reference_image_ids),
            &request.available_assets,
        );
        if self.recipe.guidance_mode == VideoSegmentGuidanceModeV1::Continuity {
            variables.insert(
                "continuity_source_video_id".into(),
                json!(self.recipe.continuity_source_video_id),
            );
        }
        let spans = source_spans_for_content(
            input.chapter_id,
            request.chapter_number,
            input.source.content,
        );
        let selected = source_spans_for_segments(&spans, std::iter::once(segment.as_ref()))?;
        let excerpt = source_span_context_excerpt(input.source.content, &selected)
            .map_err(AppError::InvalidArgument)?;
        let source = ChapterVideoSourceContext {
            content: &excerpt,
            ..input.source
        };
        let manifest = build_final_video_context_manifest(
            input.prompt_renderer,
            project_id,
            &variables,
            &source,
            &[
                "chapter_video_segment_plan",
                self.mode.frame_kind().prompt_name(),
                prompt_name,
            ],
            prompt_user,
        )
        .await?;
        let fingerprint = video_stage_fingerprint(
            prompt_name,
            &manifest,
            json!({
                "project_id": project_id,
                "chapter_id": input.chapter_id,
                "shot_number": shot_number,
                "source_span_ids": segment.source_span_ids,
                "continuity_source_video_id": variables.get("continuity_source_video_id"),
                "prompt_type": "video_prompt_draft",
                "output_contract_version": "final_video_prompt_strict_canonical_checkpoint_v2",
            }),
        );
        let allowed_refs =
            available_video_image_ids(&request.available_assets, &segment.reference_image_ids)?;
        let is_chat = self.mode == FinalPromptMode::Chat;
        let label = self.mode.label();
        let message = format!("正在生成片段 #{shot_number} 的{label}");
        let call_order = 400_i32
            .checked_add(shot_number)
            .ok_or_else(|| AppError::InvalidArgument("片段编号超过模型调用顺序范围".into()))?;
        let (trace, prompt) = render_or_restore_json_using(
            RenderOrRestoreJsonWithValidationInput {
                service: self.service,
                workflow_run_id: self.run_id,
                call_key: self.call_key.clone(),
                call_order,
                input_fingerprint_json: fingerprint,
                prompt_renderer: input.prompt_renderer,
                prompt_name,
                project_id,
                variables: &variables,
                context_manifest: manifest,
                temperature: 0.45,
                cancel_token: input.cancel_token,
                step: VideoPromptStepProgress::new(60, 100, &message)
                    .with_span(ProgressSpan::new(60, 90)),
                progress: &mut self.progress,
                chunks: &mut self.chunks,
                structured_progress: Some(video_prompt_progress_spec(is_chat)),
                checkpoint_context: "视频提示词初稿断点",
            },
            |raw| {
                let response = self.service.video_preparation.validate_video_prompt_output(
                    ValidateVideoPromptOutputInput {
                        project_id,
                        prompt_output_language: options.prompt_output_language.as_str().into(),
                        validation: VideoPromptOutputValidation::GeneratedVideo {
                            kind: if is_chat {
                                FinalVideoPromptKind::Chat
                            } else {
                                FinalVideoPromptKind::Api
                            },
                            output: Cow::Owned(raw.to_owned()),
                            shot_number,
                            segment: Cow::Borrowed(segment.as_ref()),
                            allowed_reference_ids: Cow::Borrowed(&allowed_refs),
                            label: label.into(),
                        },
                    },
                );
                async move {
                    serde_json::from_value(response.await?)
                        .map_err(|error| AppError::Internal(error.into()))
                }
            },
            GeneratedVideoPromptShot::to_json_value,
        )
        .await?;
        if input.cancel_token.is_some_and(|token| token.is_cancelled()) {
            return Err(AppError::Cancelled);
        }
        Ok(FinalVideoPromptModelOutput {
            prompt,
            trace: prepare_generation_trace(video_prompt_generation_trace(
                trace,
                Some(self.run_id),
            ))?,
        })
    }
}
