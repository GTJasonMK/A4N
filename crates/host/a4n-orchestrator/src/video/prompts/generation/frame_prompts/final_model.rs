use std::{borrow::Cow, collections::HashMap};

use a4n_db::workflow;
use a4n_domain::video_prompt::{ChapterVideoPromptRecord, PreparedVideoPromptGenerationTrace};
use a4n_video_host_contract::{
    final_prompt::{
        FinalVideoPromptHost, FinalVideoPromptModelRequest, GenerateFinalVideoPromptInput,
    },
    model_call::VideoModelValidator,
    prompt_context::FinalPromptMode,
};

use crate::video::prompts::context::VIDEO_CONTEXT_BUILDER_ASSEMBLY_CALL_KEY;
use crate::workflow::workflow_checkpoint_contract_app_error;

use super::{
    AppError, ChapterVideoPromptStageInput, OrchestratorContext, ProgressSpan, VideoPromptChunk,
    VideoPromptProgress, VideoPromptStepProgress, WorkerModelExecution,
    render_or_restore_worker_model, report_video_prompt_progress, validate_prompt_options,
    video_prompt_progress_spec, video_source_metadata,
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
        let call_key = mode.call_key(recipe.segment_number);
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
            variables: Cow::Borrowed(input.variables),
            rendered_rules: rules,
            regenerate_existing: options.regenerate_existing,
        };
        let mut host = FinalModelHost {
            service: self,
            input,
            mode,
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
        validator: &mut dyn VideoModelValidator,
    ) -> Result<PreparedVideoPromptGenerationTrace, AppError> {
        let input = &self.input;
        let shot_number = request.segment_number;
        if request.call.prompt_name != self.mode.prompt_name()
            || request.call.call_key != self.call_key
        {
            return Err(AppError::Forbidden(
                "最终视频提示词模型请求与当前工作流不匹配".into(),
            ));
        }
        let is_chat = self.mode == FinalPromptMode::Chat;
        let label = self.mode.label();
        let message = format!("正在生成片段 #{shot_number} 的{label}");
        render_or_restore_worker_model(
            WorkerModelExecution {
                service: self.service,
                workflow_run_id: self.run_id,
                prompt_renderer: input.prompt_renderer,
                project_id: input.project_id,
                cancel_token: input.cancel_token,
                step: VideoPromptStepProgress::new(60, 100, &message)
                    .with_span(ProgressSpan::new(60, 90)),
                progress: &mut self.progress,
                chunks: &mut self.chunks,
                structured_progress: Some(video_prompt_progress_spec(is_chat)),
            },
            request.call,
            validator,
        )
        .await
    }
}
