use a4n_api_contract::video::{
    AssemblyVideoImportApplicationPort, ReferenceMediaVideoImportApplicationPort,
    VideoAssemblyPlanningApplicationPort, VideoAssemblyPostprocessApplicationPort,
    VideoAssemblyPushApplicationPort, VideoPromptTimelineApplicationPort, VideoPromptUpdateResult,
    VideoSegmentPlanApplicationPort,
};
use a4n_api_contract::workflow::WorkflowCancellationSideEffectsPort;
use a4n_domain::video_prompt::{ChapterVideoPromptRecord, ChapterVideoPromptSummary};
use a4n_error::AppError;
use a4n_llm_provider_contract::provider::{ChatRequest, is_truncated_finish_reason};
use a4n_llm_trace::context_aware_chat_request_trace_json;
use a4n_orchestrator::OrchestratorContext;
use a4n_video_host_contract::ImportedVideoRecordFacts;
use a4n_video_host_contract::final_prompt::{FinalVideoPromptHost, GenerateFinalVideoPromptInput};
use a4n_video_host_contract::frame_generation::{
    FramePromptHost, FramePromptKind, FramePromptProgress, GenerateFramePromptInput,
};
use a4n_video_host_contract::model_call::VideoModelValidator;
use a4n_video_host_contract::preparation::{
    BeginVideoPromptWorkflowInput, PrepareChapterVideoInput, PrepareReferenceMediaVideoInput,
    PrepareVideoFrameImageInput, PrepareVideoPromptSourceInput, PrepareVideoSegmentPlanSourceInput,
    PreparedChapterVideo, PreparedReferenceMediaVideo, PreparedVideoPromptSource,
    PreparedVideoSegmentPlanSource, ReferenceMediaVideoTarget, ResolveVideoSegmentRecipeInput,
    ResolvedVideoSegmentRecipe, ValidateChapterVideosInput, ValidateVideoPromptReferencesInput,
    VideoPreparationPort,
};
use a4n_video_host_contract::prompt_optimization::{
    VideoPromptOptimizationModelOutput, VideoPromptOptimizationRun,
    VideoPromptOptimizationValidator,
};
use a4n_video_host_contract::segment_plan::{
    GenerateVideoSegmentPlanInput, SegmentPlanHost, SegmentPlanHostRequest,
};
use a4n_video_host_contract::timeline::{
    GenerateInsertedSegmentInput, InsertedSegmentGenerationResult, InsertedSegmentHost,
};
use a4n_video_record_worker_contract::*;
use a4n_worker_client::{
    user_principal_with_scope, validate_command_response, worker_response_payload,
};
use a4n_worker_runtime::{callback_app_error, worker_frames};
use futures::{SinkExt, StreamExt};
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::codec::{Framed, LengthDelimitedCodec};

use super::{VideoRpcClient, map_worker_response_error_for_worker};

/// Routes prompt mutations to the Video Worker and supplies shared Host services.
pub(crate) struct VideoPromptMutationApplicationAdapter {
    worker: Arc<VideoRpcClient>,
    orchestrator: Arc<OrchestratorContext>,
}

impl VideoPromptMutationApplicationAdapter {
    pub(crate) fn new(worker: Arc<VideoRpcClient>, orchestrator: Arc<OrchestratorContext>) -> Self {
        Self {
            worker,
            orchestrator,
        }
    }

    async fn synchronize_cancellations(
        &self,
        mut outcome: VideoPromptMutationOutcome,
    ) -> Result<VideoPromptMutationOutcome, AppError> {
        for cancellation in std::mem::take(&mut outcome.cancelled_workflows) {
            self.orchestrator
                .apply_cancellation_side_effects(
                    cancellation,
                    a4n_api_contract::video::VIDEO_PROMPT_DEPENDENCY_VIDEO_DELETION_REASON,
                )
                .await
                .map_err(|error| AppError::InvalidState {
                    current: "video_prompt_mutation_committed".into(),
                    operation: format!("视频提示词变更已提交，队列取消同步失败：{error}"),
                })?;
        }
        Ok(outcome)
    }
}

#[async_trait::async_trait]
impl a4n_api_contract::video::VideoPromptMutationApplicationPort
    for VideoPromptMutationApplicationAdapter
{
    async fn update_chapter_video_prompt(
        &self,
        user_id: i64,
        prompt_id: i64,
        input: a4n_api_contract::video::UpdateChapterVideoPromptInput,
    ) -> Result<a4n_api_contract::video::VideoPromptUpdateResult, AppError> {
        let outcome = self
            .synchronize_cancellations(
                self.worker
                    .mutate_video_prompt(
                        user_id,
                        prompt_id,
                        a4n_api_contract::video::VideoPromptMutation::Update { input },
                    )
                    .await?,
            )
            .await?;
        updated_prompt_result(outcome)
    }

    async fn delete_chapter_video_prompt(
        &self,
        user_id: i64,
        prompt_id: i64,
        downstream_strategy: a4n_api_contract::video::DownstreamConflictStrategy,
    ) -> Result<a4n_api_contract::video::VideoPromptDeleteResult, AppError> {
        let outcome = self
            .synchronize_cancellations(
                self.worker
                    .mutate_video_prompt(
                        user_id,
                        prompt_id,
                        a4n_api_contract::video::VideoPromptMutation::Delete {
                            downstream_strategy,
                        },
                    )
                    .await?,
            )
            .await?;
        Ok(a4n_api_contract::video::VideoPromptDeleteResult {
            deletion: outcome.deletion,
        })
    }

    async fn optimize_chapter_video_prompt(
        &self,
        user_id: i64,
        prompt_id: i64,
        input: a4n_api_contract::video::OptimizeChapterVideoPromptInput,
        prompt_renderer: &dyn a4n_api_contract::prompt::PromptRenderPort,
    ) -> Result<a4n_api_contract::video::VideoPromptUpdateResult, AppError> {
        self.optimize_video_prompt(user_id, prompt_id, input, prompt_renderer)
            .await
    }
}

fn updated_prompt_result(
    outcome: VideoPromptMutationOutcome,
) -> Result<VideoPromptUpdateResult, AppError> {
    let prompt = outcome.prompt.ok_or_else(|| {
        AppError::ConfigError("Video Worker did not return the updated prompt".into())
    })?;
    Ok(VideoPromptUpdateResult {
        prompt,
        deletion: outcome.deletion,
    })
}

impl VideoPromptMutationApplicationAdapter {
    async fn optimize_video_prompt(
        &self,
        user_id: i64,
        prompt_id: i64,
        input: OptimizeChapterVideoPromptInput,
        renderer: &dyn a4n_api_contract::prompt::PromptRenderPort,
    ) -> Result<VideoPromptUpdateResult, AppError> {
        let operation = VIDEO_PROMPT_OPTIMIZE_OPERATION;
        let principal = user_principal_with_scope(user_id, None, "user_id 必须大于 0")?;
        let (transport, envelope) = self
            .worker
            .rpc
            .resolve_command(principal, None, operation, false)?;
        let stream = transport
            .encode_command(
                operation,
                envelope.clone(),
                &OptimizeVideoPromptInput { prompt_id, input },
            )
            .map_err(|error| self.worker.rpc.command_error(error))?
            .open_stream()
            .await
            .map_err(|error| self.worker.rpc.command_error(error))?;
        let mut stream = OptimizationStream {
            frames: worker_frames(stream),
            timeout: transport.request_timeout(),
        };
        let mut workflow_run_id = None;
        let result = async {
            let mut prepared = None::<(String, ChatRequest)>;
            loop {
                let reply = match stream.receive().await? {
                    VideoOptimizationWorkerFrame::Prepare(draft)
                        if prepared.is_none() && workflow_run_id.is_none() =>
                    {
                        let prompt_name = draft.prompt_name.clone();
                        let request = self
                            .orchestrator
                            .prepare_worker_json_call(user_id, renderer, *draft)
                            .await?;
                        let audit = context_aware_chat_request_trace_json(&request)?;
                        prepared = Some((prompt_name, request));
                        VideoOptimizationHostFrame::Prepare(audit)
                    }
                    VideoOptimizationWorkerFrame::Begin(input) if workflow_run_id.is_none() => {
                        let (_, request) = prepared
                            .as_mut()
                            .ok_or_else(unexpected_optimization_frame)?;
                        let trace = request
                            .trace_context
                            .as_mut()
                            .ok_or_else(unexpected_optimization_frame)?;
                        if input.project_id != trace.project_id
                            || input.root_project_id != trace.root_project_id
                            || input.workflow_kind != trace.workflow
                            || input.current_step_key != trace.call_key
                            || input.scope_id != Some(prompt_id)
                            || input.active_task_id.is_some()
                        {
                            return Err(unexpected_optimization_frame());
                        }
                        let fingerprint = input
                            .input_fingerprint_json
                            .as_ref()
                            .ok_or_else(unexpected_optimization_frame)?;
                        let input_fingerprint_sha256 =
                            a4n_domain::generation::canonical_json_sha256(fingerprint)?;
                        let run = self
                            .orchestrator
                            .begin_or_resume_workflow_run_validated(*input)
                            .await?;
                        workflow_run_id = Some(run.id);
                        trace.workflow_run_id = workflow_run_id;
                        trace.input_fingerprint_sha256 = Some(input_fingerprint_sha256.clone());
                        VideoOptimizationHostFrame::Begin(VideoPromptOptimizationRun {
                            workflow_run_id: run.id,
                            input_fingerprint_sha256,
                        })
                    }
                    VideoOptimizationWorkerFrame::Model if workflow_run_id.is_some() => {
                        let (prompt_name, request) =
                            prepared.take().ok_or_else(unexpected_optimization_frame)?;
                        VideoOptimizationHostFrame::Model(
                            self.execute_model(request, &prompt_name, &mut stream)
                                .await?,
                        )
                    }
                    VideoOptimizationWorkerFrame::Result(response) => {
                        validate_command_response(
                            &envelope.request_id,
                            &envelope.trace_id,
                            &*response,
                        )
                        .map_err(|error| AppError::ConfigError(error.to_string()))?;
                        let outcome = worker_response_payload(
                            *response,
                            VIDEO_RECORD_WORKER_ID,
                            Some(operation),
                            |error| callback_app_error(error.clone(), "执行视频提示词优化"),
                        )?;
                        if workflow_run_id.is_none() {
                            return Err(unexpected_optimization_frame());
                        }
                        return updated_prompt_result(
                            self.synchronize_cancellations(outcome).await?,
                        );
                    }
                    _ => return Err(unexpected_optimization_frame()),
                };
                stream.send(reply).await?;
            }
        }
        .await;
        // Keep the run on the Host so a disconnected Worker cannot strand it in running.
        match workflow_run_id {
            Some(id) => {
                self.orchestrator
                    .finalize_workflow_result(id, result, "视频提示词优化")
                    .await
            }
            None => result,
        }
    }

    async fn execute_model(
        &self,
        request: ChatRequest,
        prompt_name: &str,
        validator: &mut dyn VideoPromptOptimizationValidator,
    ) -> Result<VideoPromptOptimizationModelOutput, AppError> {
        let response = self
            .orchestrator
            .stream_complete_llm(request.clone())
            .await
            .map_err(|error| {
                a4n_error::llm_step_error(&format!("视频提示词步骤 {prompt_name}"), error)
            })?;
        if is_truncated_finish_reason(response.finish_reason.as_deref()) {
            return Err(AppError::InvalidArgument(
                "优化视频提示词输出达到模型 max_output_tokens 上限，返回 JSON 被截断；请提高模型输出上限，或缩短本次提示词后重试".into(),
            ));
        }
        let validator = tokio::sync::Mutex::new(validator);
        self.orchestrator
            .validate_llm_response_using(&request, response, prompt_name, None, |raw| {
                let raw = raw.to_owned();
                let validator = &validator;
                async move { validator.lock().await.validate(&raw).await }
            })
            .await
            .map(|(response, ())| VideoPromptOptimizationModelOutput {
                response_text: response.message.content,
                usage: response.usage,
                finish_reason: response.finish_reason,
            })
    }
}

impl VideoRpcClient {
    async fn mutate_video_prompt(
        &self,
        user_id: i64,
        prompt_id: i64,
        mutation: VideoPromptMutation,
    ) -> Result<VideoPromptMutationOutcome, AppError> {
        self.rpc
            .command(
                user_id,
                None,
                VIDEO_PROMPT_MUTATE_OPERATION,
                VideoPromptMutationInput {
                    prompt_id,
                    mutation,
                },
            )
            .await
    }
}

struct OptimizationStream<S> {
    frames: Framed<S, LengthDelimitedCodec>,
    timeout: std::time::Duration,
}

impl<S: AsyncRead + AsyncWrite + Unpin> OptimizationStream<S> {
    async fn send(&mut self, frame: VideoOptimizationHostFrame) -> Result<(), AppError> {
        self.frames
            .send(serde_json::to_vec(&frame)?.into())
            .await
            .map_err(frame_prompt_stream_error)
    }

    async fn receive(&mut self) -> Result<VideoOptimizationWorkerFrame, AppError> {
        let frame = tokio::time::timeout(self.timeout, self.frames.next())
            .await
            .map_err(|_| AppError::Timeout("等待视频提示词优化 Worker 超时".into()))?
            .ok_or_else(|| AppError::ConfigError("视频提示词优化 Worker 已断开连接".into()))?
            .map_err(frame_prompt_stream_error)?;
        Ok(serde_json::from_slice(&frame)?)
    }
}

#[async_trait::async_trait]
impl<S: AsyncRead + AsyncWrite + Unpin + Send> VideoPromptOptimizationValidator
    for OptimizationStream<S>
{
    async fn validate(&mut self, raw: &str) -> Result<(), AppError> {
        self.send(VideoOptimizationHostFrame::Validate(raw.into()))
            .await?;
        match self.receive().await? {
            VideoOptimizationWorkerFrame::Validation(result) => {
                result.map_err(|error| callback_app_error(error, "校验视频提示词优化结果"))
            }
            _ => Err(unexpected_optimization_frame()),
        }
    }
}

fn unexpected_optimization_frame() -> AppError {
    AppError::ConfigError("视频提示词优化 Worker 返回了不匹配的消息".into())
}

#[async_trait::async_trait]
impl ReferenceMediaVideoImportApplicationPort for VideoRpcClient {
    async fn create_imported_reference_media_video_record(
        &self,
        user_id: i64,
        target: ReferenceMediaVideoTarget<'_>,
        facts: ImportedVideoRecordFacts<'_>,
    ) -> Result<i64, AppError> {
        self.rpc
            .command(
                user_id,
                Some(target.project_id),
                VIDEO_REFERENCE_MEDIA_IMPORT_OPERATION,
                CreateImportedReferenceMediaVideoInput {
                    target,
                    properties: facts.properties,
                    source_file_name: facts.source_file_name.into(),
                    source_extension: facts.source_extension.into(),
                    imported_at: facts.imported_at.into(),
                },
            )
            .await
    }
}

#[async_trait::async_trait]
impl AssemblyVideoImportApplicationPort for VideoRpcClient {
    async fn create_imported_assembly_insert_video_record(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
        workflow_mode: &str,
        insert_after_video_id: Option<i64>,
        facts: ImportedVideoRecordFacts<'_>,
    ) -> Result<a4n_api_contract::video::VideoImportRecordSummary, AppError> {
        self.rpc
            .command(
                user_id,
                Some(project_id),
                VIDEO_RECORD_IMPORT_ASSEMBLY_INSERT_OPERATION,
                CreateImportedAssemblyInsertVideoInput {
                    project_id,
                    chapter_id,
                    workflow_mode: workflow_mode.into(),
                    insert_after_video_id,
                    properties: facts.properties,
                    source_file_name: facts.source_file_name.into(),
                    source_extension: facts.source_extension.into(),
                    imported_at: facts.imported_at.into(),
                },
            )
            .await
    }
}

#[async_trait::async_trait]
impl VideoSegmentPlanApplicationPort for VideoRpcClient {
    async fn update_chapter_video_segment_plan(
        &self,
        user_id: i64,
        prompt_id: i64,
        input: UpdateChapterVideoSegmentPlanInput,
    ) -> Result<ChapterVideoPromptSummary, AppError> {
        self.rpc
            .command(
                user_id,
                None,
                VIDEO_SEGMENT_PLAN_UPDATE_OPERATION,
                UpdateVideoSegmentPlanInput { prompt_id, input },
            )
            .await
    }

    async fn load_video_segment_plan_draft(
        &self,
        user_id: i64,
        input: LoadVideoSegmentPlanDraftInput,
    ) -> Result<VideoSegmentPlanDraftSummary, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                VIDEO_PROMPT_DRAFT_LOAD_OPERATION,
                input,
            )
            .await
    }

    async fn update_video_segment_plan_draft_recipe(
        &self,
        user_id: i64,
        input: UpdateVideoSegmentPlanDraftRecipeInput,
    ) -> Result<(), AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                VIDEO_PROMPT_DRAFT_UPDATE_OPERATION,
                input,
            )
            .await
    }

    async fn update_chapter_video_segment_recipe(
        &self,
        user_id: i64,
        prompt_id: i64,
        recipe: VideoSegmentExecutionRecipeV1,
    ) -> Result<Vec<VideoSegmentExecutionRecipeV1>, AppError> {
        self.rpc
            .command(
                user_id,
                None,
                VIDEO_PROMPT_RECIPE_UPDATE_OPERATION,
                UpdateChapterVideoSegmentRecipeInput { prompt_id, recipe },
            )
            .await
    }
}

#[async_trait::async_trait]
impl VideoPromptTimelineApplicationPort for VideoRpcClient {
    async fn get_video_timeline(
        &self,
        user_id: i64,
        input: GetVideoTimelineInput,
    ) -> Result<VideoTimelineSummary, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                VIDEO_TIMELINE_GET_OPERATION,
                input,
            )
            .await
    }

    async fn commit_inserted_segment_draft(
        &self,
        user_id: i64,
        input: CommitInsertedSegmentDraftInput,
    ) -> Result<VideoTimelineSummary, AppError> {
        self.rpc
            .command(user_id, None, VIDEO_TIMELINE_COMMIT_OPERATION, input)
            .await
    }

    async fn move_video_timeline_item(
        &self,
        user_id: i64,
        input: MoveInsertedSegmentInput,
    ) -> Result<VideoTimelineSummary, AppError> {
        self.rpc
            .command(user_id, None, VIDEO_TIMELINE_MOVE_OPERATION, input)
            .await
    }

    async fn delete_video_timeline_item(
        &self,
        user_id: i64,
        input: DeleteInsertedSegmentInput,
    ) -> Result<VideoTimelineSummary, AppError> {
        self.rpc
            .command(user_id, None, VIDEO_TIMELINE_DELETE_OPERATION, input)
            .await
    }
}

enum VideoPromptStreamHost<'a> {
    Frame(&'a mut dyn FramePromptHost),
    Final(&'a mut dyn FinalVideoPromptHost),
    SegmentPlan(&'a mut dyn SegmentPlanHost),
    Inserted(&'a mut dyn InsertedSegmentHost),
}

fn generated_prompt_rows(
    result: VideoPromptGenerationResult,
) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
    match result {
        VideoPromptGenerationResult::Prompts(rows) => Ok(rows),
        _ => Err(AppError::ConfigError(
            "视频提示词 Worker 返回了不匹配的生成结果".into(),
        )),
    }
}

struct GenerationModelValidator<'a, S> {
    frames: &'a mut Framed<S, LengthDelimitedCodec>,
    timeout: std::time::Duration,
}

#[async_trait::async_trait]
impl<S: AsyncRead + AsyncWrite + Unpin + Send> VideoModelValidator
    for GenerationModelValidator<'_, S>
{
    async fn validate(&mut self, raw: &str) -> Result<serde_json::Value, AppError> {
        self.frames
            .send(
                serde_json::to_vec(&VideoPromptModelHostReply::<()>::Validate(raw.into()))?.into(),
            )
            .await
            .map_err(frame_prompt_stream_error)?;
        let frame = tokio::time::timeout(self.timeout, self.frames.next())
            .await
            .map_err(|_| AppError::Timeout("等待视频提示词 Worker 校验超时".into()))?
            .ok_or_else(|| AppError::ConfigError("视频提示词 Worker 已断开连接".into()))?
            .map_err(frame_prompt_stream_error)?;
        match serde_json::from_slice::<VideoPromptWorkerFrame<'static>>(&frame)? {
            VideoPromptWorkerFrame::Validation(result) => {
                result.map_err(|error| callback_app_error(error, "校验视频提示词输出"))
            }
            _ => Err(AppError::ConfigError(
                "视频提示词 Worker 返回了不匹配的校验消息".into(),
            )),
        }
    }
}

impl VideoRpcClient {
    async fn run_video_prompt(
        &self,
        user_id: i64,
        project_id: i64,
        input: VideoPromptGenerationRequest<'_>,
        mut host: VideoPromptStreamHost<'_>,
    ) -> Result<VideoPromptGenerationResult, AppError> {
        let operation = VIDEO_PROMPT_GENERATE_OPERATION;
        let project_id = Some(project_id);
        let mut remaining_calls = match &input {
            VideoPromptGenerationRequest::Frame(input) => input.prompt_batch_size,
            VideoPromptGenerationRequest::Final(_) => 1,
            VideoPromptGenerationRequest::SegmentPlan(_) => 0,
            VideoPromptGenerationRequest::Inserted(_) => 1,
        };
        let principal =
            user_principal_with_scope(user_id, project_id, "user_id 和 project_id 必须大于 0")?;
        let (transport, envelope) = self
            .rpc
            .resolve_command(principal, project_id, operation, false)?;
        let stream = transport
            .encode_command(operation, envelope.clone(), &input)
            .map_err(|error| self.rpc.command_error(error))?
            .open_stream()
            .await
            .map_err(|error| self.rpc.command_error(error))?;
        let mut stream = worker_frames(stream);
        let mut previous_call = None;
        let mut committed_frame = None;
        loop {
            let frame = tokio::time::timeout(transport.request_timeout(), stream.next())
                .await
                .map_err(|_| AppError::Timeout("等待视频提示词 Worker 超时".into()))?
                .ok_or_else(|| AppError::ConfigError("视频提示词 Worker 已断开连接".into()))?
                .map_err(frame_prompt_stream_error)?;
            match (
                serde_json::from_slice::<VideoPromptWorkerFrame<'static>>(&frame)?,
                &input,
                &mut host,
            ) {
                (
                    VideoPromptWorkerFrame::Progress(update),
                    VideoPromptGenerationRequest::Frame(input),
                    VideoPromptStreamHost::Frame(host),
                ) => {
                    if let FramePromptProgress::Committed { frame_number, .. } = &update {
                        if !input
                            .kind
                            .frame_numbers(input.target_segment_number)
                            .contains(frame_number)
                        {
                            return Err(AppError::ConfigError(
                                "帧提示词 Worker 返回了无效的已保存帧编号".into(),
                            ));
                        }
                        committed_frame = Some(*frame_number);
                    }
                    host.progress(update).await?;
                }
                (
                    VideoPromptWorkerFrame::Model(request),
                    VideoPromptGenerationRequest::Frame(input),
                    VideoPromptStreamHost::Frame(host),
                ) => {
                    let frame_numbers = input.kind.frame_numbers(input.target_segment_number);
                    let number = request.frame_number;
                    if remaining_calls <= 0
                        || !frame_numbers.contains(&number)
                        || previous_call.is_some_and(|previous| {
                            committed_frame != Some(previous)
                                || number.checked_sub(1) != Some(previous)
                        })
                        || (previous_call.is_none()
                            && input.regenerate_existing
                            && number != *frame_numbers.start())
                        || request.previous_frame_image_id.is_some_and(|id| {
                            id <= 0 || input.kind != FramePromptKind::Boundary || number != 2
                        })
                    {
                        return Err(AppError::ConfigError(
                            "帧提示词 Worker 请求了无效的模型调用顺序".into(),
                        ));
                    }
                    remaining_calls -= 1;
                    previous_call = Some(number);
                    let output = host
                        .model(
                            request,
                            &mut GenerationModelValidator {
                                frames: &mut stream,
                                timeout: transport.request_timeout(),
                            },
                        )
                        .await?;
                    stream
                        .send(
                            serde_json::to_vec(&VideoPromptModelHostReply::Completed(Box::new(
                                output,
                            )))?
                            .into(),
                        )
                        .await
                        .map_err(frame_prompt_stream_error)?;
                }
                (
                    VideoPromptWorkerFrame::FinalModel(request),
                    VideoPromptGenerationRequest::Final(input),
                    VideoPromptStreamHost::Final(host),
                ) => {
                    if remaining_calls != 1
                        || request.segment_number != input.recipe.segment_number
                        || request.duration_secs != input.recipe.duration_secs
                        || request.aspect_ratio != input.recipe.aspect_ratio
                    {
                        return Err(AppError::ConfigError(
                            "Worker 请求了无效的最终视频提示词模型调用".into(),
                        ));
                    }
                    remaining_calls = 0;
                    let output = host
                        .model(
                            request,
                            &mut GenerationModelValidator {
                                frames: &mut stream,
                                timeout: transport.request_timeout(),
                            },
                        )
                        .await?;
                    stream
                        .send(
                            serde_json::to_vec(&VideoPromptModelHostReply::Completed(Box::new(
                                output,
                            )))?
                            .into(),
                        )
                        .await
                        .map_err(frame_prompt_stream_error)?;
                }
                (
                    VideoPromptWorkerFrame::SegmentPlan(request),
                    VideoPromptGenerationRequest::SegmentPlan(_),
                    VideoPromptStreamHost::SegmentPlan(host),
                ) => {
                    let output = match request {
                        SegmentPlanHostRequest::RenderRules => {
                            serde_json::to_vec(&host.render_rules().await?)?
                        }
                        SegmentPlanHostRequest::Prepare { index, call } => {
                            serde_json::to_vec(&VideoPromptModelHostReply::Completed(
                                host.prepare(
                                    index,
                                    *call,
                                    &mut GenerationModelValidator {
                                        frames: &mut stream,
                                        timeout: transport.request_timeout(),
                                    },
                                )
                                .await?,
                            ))?
                        }
                        SegmentPlanHostRequest::Generate {
                            index,
                            progress_start,
                            progress_end,
                        } => serde_json::to_vec(&VideoPromptModelHostReply::Completed(
                            host.generate(
                                index,
                                progress_start,
                                progress_end,
                                &mut GenerationModelValidator {
                                    frames: &mut stream,
                                    timeout: transport.request_timeout(),
                                },
                            )
                            .await?,
                        ))?,
                        SegmentPlanHostRequest::Save { index, artifacts } => {
                            serde_json::to_vec(&host.save(index, artifacts).await?)?
                        }
                        SegmentPlanHostRequest::Progress(update) => {
                            host.progress(update).await?;
                            serde_json::to_vec(&())?
                        }
                    };
                    stream
                        .send(output.into())
                        .await
                        .map_err(frame_prompt_stream_error)?;
                }
                (
                    VideoPromptWorkerFrame::BeginInserted(request),
                    VideoPromptGenerationRequest::Inserted(_),
                    VideoPromptStreamHost::Inserted(host),
                ) => {
                    let run_id = host.begin(*request).await?;
                    stream
                        .send(serde_json::to_vec(&run_id)?.into())
                        .await
                        .map_err(frame_prompt_stream_error)?;
                }
                (
                    VideoPromptWorkerFrame::InsertedModel(call),
                    VideoPromptGenerationRequest::Inserted(_),
                    VideoPromptStreamHost::Inserted(host),
                ) => {
                    if remaining_calls != 1 {
                        return Err(AppError::ConfigError("插入片段 Worker 重复请求模型".into()));
                    }
                    remaining_calls = 0;
                    let trace = host
                        .model(
                            *call,
                            &mut GenerationModelValidator {
                                frames: &mut stream,
                                timeout: transport.request_timeout(),
                            },
                        )
                        .await?;
                    stream
                        .send(
                            serde_json::to_vec(&VideoPromptModelHostReply::Completed(Box::new(
                                trace,
                            )))?
                            .into(),
                        )
                        .await
                        .map_err(frame_prompt_stream_error)?;
                }
                (VideoPromptWorkerFrame::Result(response), _, _) => {
                    validate_command_response(&envelope.request_id, &envelope.trace_id, &response)
                        .map_err(|error| AppError::ConfigError(error.to_string()))?;
                    if response.operation.operation_id != operation {
                        return Err(AppError::ConfigError(
                            "视频提示词 Worker 返回了其他操作的结果".into(),
                        ));
                    }
                    return worker_response_payload(
                        response,
                        VIDEO_RECORD_WORKER_ID,
                        Some(operation),
                        |error| {
                            map_worker_response_error_for_worker(
                                error,
                                VIDEO_RECORD_WORKER_ID,
                                operation,
                            )
                        },
                    );
                }
                _ => {
                    return Err(AppError::ConfigError(
                        "视频提示词 Worker 返回了不匹配的消息".into(),
                    ));
                }
            }
        }
    }
}

#[async_trait::async_trait]
impl VideoPreparationPort for VideoRpcClient {
    async fn prepare_frame_image(
        &self,
        user_id: i64,
        input: PrepareVideoFrameImageInput,
    ) -> Result<Vec<i64>, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                VIDEO_PROMPT_PREPARE_FRAME_IMAGE_OPERATION,
                input,
            )
            .await
    }

    async fn generate_final_video_prompt(
        &self,
        user_id: i64,
        input: GenerateFinalVideoPromptInput<'_>,
        host: &mut dyn FinalVideoPromptHost,
    ) -> Result<ChapterVideoPromptRecord, AppError> {
        let rows = self
            .run_video_prompt(
                user_id,
                input.project_id,
                VideoPromptGenerationRequest::Final(input),
                VideoPromptStreamHost::Final(host),
            )
            .await?;
        let [row] = <[_; 1]>::try_from(generated_prompt_rows(rows)?)
            .map_err(|_| AppError::ConfigError("Worker 未返回唯一的最终视频提示词".into()))?;
        Ok(row)
    }

    async fn generate_frame_prompt(
        &self,
        user_id: i64,
        input: GenerateFramePromptInput<'_>,
        host: &mut dyn FramePromptHost,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
        self.run_video_prompt(
            user_id,
            input.project_id,
            VideoPromptGenerationRequest::Frame(input),
            VideoPromptStreamHost::Frame(host),
        )
        .await
        .and_then(generated_prompt_rows)
    }

    async fn generate_video_segment_plan(
        &self,
        user_id: i64,
        input: GenerateVideoSegmentPlanInput<'_>,
        host: &mut dyn SegmentPlanHost,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
        self.run_video_prompt(
            user_id,
            input.project_id,
            VideoPromptGenerationRequest::SegmentPlan(input),
            VideoPromptStreamHost::SegmentPlan(host),
        )
        .await
        .and_then(generated_prompt_rows)
    }

    async fn prepare_chapter_video(
        &self,
        user_id: i64,
        input: PrepareChapterVideoInput,
    ) -> Result<PreparedChapterVideo, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                VIDEO_PROMPT_PREPARE_CHAPTER_OPERATION,
                input,
            )
            .await
    }

    async fn prepare_reference_media_video(
        &self,
        user_id: i64,
        input: PrepareReferenceMediaVideoInput<'_>,
    ) -> Result<PreparedReferenceMediaVideo, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.target.project_id),
                VIDEO_REFERENCE_MEDIA_PREPARE_OPERATION,
                input,
            )
            .await
    }

    async fn validate_chapter_videos(
        &self,
        user_id: i64,
        input: ValidateChapterVideosInput,
    ) -> Result<Vec<i64>, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                VIDEO_PROMPT_VALIDATE_BATCH_OPERATION,
                input,
            )
            .await
    }

    async fn resolve_video_segment_recipe(
        &self,
        user_id: i64,
        input: ResolveVideoSegmentRecipeInput,
    ) -> Result<ResolvedVideoSegmentRecipe, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                VIDEO_PROMPT_RESOLVE_RECIPE_OPERATION,
                input,
            )
            .await
    }

    async fn validate_video_prompt_references(
        &self,
        user_id: i64,
        input: ValidateVideoPromptReferencesInput,
    ) -> Result<(), AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                VIDEO_PROMPT_VALIDATE_REFERENCES_OPERATION,
                input,
            )
            .await
    }

    async fn prepare_video_prompt_source(
        &self,
        user_id: i64,
        input: PrepareVideoPromptSourceInput,
    ) -> Result<PreparedVideoPromptSource, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                VIDEO_PROMPT_PREPARE_SOURCE_OPERATION,
                input,
            )
            .await
    }

    async fn begin_video_prompt_workflow(
        &self,
        user_id: i64,
        input: BeginVideoPromptWorkflowInput,
    ) -> Result<a4n_domain::workflow::WorkflowRunSummary, AppError> {
        self.rpc
            .command(
                user_id,
                input.claim.run.project_id,
                VIDEO_PROMPT_BEGIN_WORKFLOW_OPERATION,
                input,
            )
            .await
    }

    async fn prepare_video_segment_plan_source(
        &self,
        user_id: i64,
        input: PrepareVideoSegmentPlanSourceInput,
    ) -> Result<PreparedVideoSegmentPlanSource, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                VIDEO_PROMPT_PREPARE_SEGMENT_PLAN_SOURCE_OPERATION,
                input,
            )
            .await
    }

    async fn list_video_prompt_summaries(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<Vec<ChapterVideoPromptSummary>, AppError> {
        self.rpc
            .command(
                user_id,
                Some(project_id),
                VIDEO_PROMPT_LIST_OPERATION,
                ChapterVideosInput {
                    project_id,
                    chapter_id,
                },
            )
            .await
    }

    async fn generate_inserted_segment_draft(
        &self,
        user_id: i64,
        input: GenerateInsertedSegmentInput,
        host: &mut dyn InsertedSegmentHost,
    ) -> Result<InsertedSegmentGenerationResult, AppError> {
        match self
            .run_video_prompt(
                user_id,
                input.project_id,
                VideoPromptGenerationRequest::Inserted(input),
                VideoPromptStreamHost::Inserted(host),
            )
            .await?
        {
            VideoPromptGenerationResult::Inserted(result) => Ok(result),
            _ => Err(AppError::ConfigError(
                "插入片段 Worker 返回了不匹配的生成结果".into(),
            )),
        }
    }
}

fn frame_prompt_stream_error(error: std::io::Error) -> AppError {
    AppError::ConfigError(format!("帧提示词跨进程连接失败：{error}"))
}

#[async_trait::async_trait]
impl VideoAssemblyPlanningApplicationPort for VideoRpcClient {
    async fn assembly_records(
        &self,
        user_id: i64,
        input: AssemblyRecordsInput,
    ) -> Result<Option<AssemblyPreviewPlan>, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                VIDEO_ASSEMBLY_RECORDS_OPERATION,
                input,
            )
            .await
    }
}

#[async_trait::async_trait]
impl VideoAssemblyPostprocessApplicationPort for VideoRpcClient {
    async fn prepare_assembly_postprocess_edit(
        &self,
        user_id: i64,
        input: PrepareAssemblyPostprocessEditInput,
    ) -> Result<AssemblyPostprocessPlan, AppError> {
        self.rpc
            .command(
                user_id,
                None,
                VIDEO_ASSEMBLY_PREPARE_POSTPROCESS_OPERATION,
                input,
            )
            .await
    }

    async fn create_assembly_postprocess_edit_record(
        &self,
        user_id: i64,
        input: AssemblyPostprocessEditRecordInput,
    ) -> Result<PreparedAssemblyPostprocessEditRecord, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                VIDEO_ASSEMBLY_CREATE_POSTPROCESS_OPERATION,
                input,
            )
            .await
    }
}

#[async_trait::async_trait]
impl VideoAssemblyPushApplicationPort for VideoRpcClient {
    async fn create_assembly_push_record(
        &self,
        user_id: i64,
        input: CreateAssemblyPushRecordInput,
    ) -> Result<PreparedAssemblyPushRecord, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                VIDEO_ASSEMBLY_CREATE_PUSH_OPERATION,
                input,
            )
            .await
    }

    async fn update_assembly_push_status(
        &self,
        user_id: i64,
        video_id: i64,
        input: UpdateAssemblyPushStatusInput,
    ) -> Result<GeneratedVideoSummary, AppError> {
        self.rpc
            .command(
                user_id,
                None,
                VIDEO_ASSEMBLY_UPDATE_PUSH_STATUS_OPERATION,
                AssemblyPushStatusInput { video_id, input },
            )
            .await
    }
}
