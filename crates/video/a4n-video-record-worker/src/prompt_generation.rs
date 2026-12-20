use a4n_domain::video_prompt::PreparedVideoPromptGenerationTrace;
use a4n_domain::workflow::{ClaimExclusiveWorkflowRunInput, UpsertWorkflowRunInput};
use a4n_error::AppError;
use a4n_llm_context::ContextAwareJsonPromptDraft;
use a4n_video_host_contract::{
    final_prompt::{FinalVideoPromptHost, FinalVideoPromptModelRequest},
    frame_generation::{FramePromptHost, FramePromptModelRequest, FramePromptProgress},
    model_call::{PreparedVideoModelCall, VideoModelCall, VideoModelValidator},
    preparation::VideoPreparationPort,
    prompt_optimization::{
        VideoPromptOptimizationHost, VideoPromptOptimizationModelOutput,
        VideoPromptOptimizationRun, VideoPromptOptimizationValidator,
    },
    segment_plan::{SegmentPlanHost, SegmentPlanHostRequest, SegmentPlanProgress},
    timeline::InsertedSegmentHost,
};
use a4n_video_record_worker_contract::{
    OptimizeVideoPromptInput, VIDEO_PROMPT_GENERATE_OPERATION, VIDEO_PROMPT_OPTIMIZE_OPERATION,
    VideoOptimizationHostFrame, VideoOptimizationWorkerFrame, VideoPromptGenerationRequest,
    VideoPromptGenerationResult, VideoPromptModelHostReply, VideoPromptWorkerFrame, WorkerResponse,
};
use a4n_worker_contract::{WorkerError, WorkerFailure};
use a4n_worker_db_adapter::map_app_error;
use a4n_worker_runtime::{accept_worker_stream, callback_failure, worker_frames};
use axum::{
    extract::{Request, State},
    response::Response,
};
use futures::{SinkExt, StreamExt};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::codec::{Framed, LengthDelimitedCodec};

use crate::{
    VideoRecordApplication, WorkerState, validate_request, validate_required_project_scope,
};

pub(super) async fn generate(State(state): State<WorkerState>, request: Request) -> Response {
    let database = state.database.clone();
    accept_worker_stream(
        request,
        |headers| state.authorized(headers),
        |request| {
            crate::prompt_context::validation_request::<VideoPromptGenerationRequest<'static>>(
                &state, request,
            )
        },
        |request, stream| async move {
            let (identity, input) = request.replace_payload(());
            let mut host = StreamHost {
                frames: worker_frames(stream),
            };
            let result = async {
                validate_request(&identity, VIDEO_PROMPT_GENERATE_OPERATION)?;
                let user_id = identity.principal.require_user_id()?;
                let (project_id, chapter_id, run_id) = match &input {
                    VideoPromptGenerationRequest::Frame(input) => (
                        input.project_id,
                        input.chapter_id,
                        Some(input.workflow_run_id),
                    ),
                    VideoPromptGenerationRequest::Final(input) => (
                        input.project_id,
                        input.chapter_id,
                        Some(input.workflow_run_id),
                    ),
                    VideoPromptGenerationRequest::SegmentPlan(input) => (
                        input.project_id,
                        input.chapter_id,
                        Some(input.workflow_run_id),
                    ),
                    VideoPromptGenerationRequest::Inserted(input) => {
                        (input.project_id, input.chapter_id, None)
                    }
                };
                validate_required_project_scope(&identity, project_id)?;
                WorkerFailure::require_positive_id(chapter_id, "chapter_id")?;
                if let Some(run_id) = run_id {
                    WorkerFailure::require_positive_id(run_id, "workflow_run_id")?;
                }
                let app = VideoRecordApplication::new(database);
                match input {
                    VideoPromptGenerationRequest::Frame(input) => app
                        .generate_frame_prompt(user_id, input, &mut host)
                        .await
                        .map(VideoPromptGenerationResult::Prompts),
                    VideoPromptGenerationRequest::Final(input) => app
                        .generate_final_video_prompt(user_id, input, &mut host)
                        .await
                        .map(|row| VideoPromptGenerationResult::Prompts(vec![row])),
                    VideoPromptGenerationRequest::SegmentPlan(input) => app
                        .generate_video_segment_plan(user_id, input, &mut host)
                        .await
                        .map(VideoPromptGenerationResult::Prompts),
                    VideoPromptGenerationRequest::Inserted(input) => app
                        .generate_inserted_segment_draft(user_id, input, &mut host)
                        .await
                        .map(VideoPromptGenerationResult::Inserted),
                }
                .map_err(map_app_error)
            }
            .await;
            let response = match result {
                Ok(rows) => WorkerResponse::completed_for(&identity, rows),
                Err(error) => WorkerResponse::failed_for(&identity, error.into()),
            };
            if let Err(error) = host.send(VideoPromptWorkerFrame::Result(response)).await {
                tracing::debug!(%error, "视频提示词连接结束");
            }
        },
    )
    .await
}

pub(super) async fn optimize(State(state): State<WorkerState>, request: Request) -> Response {
    let database = state.database.clone();
    accept_worker_stream(
        request,
        |headers| state.authorized(headers),
        |request| {
            crate::prompt_context::validation_request::<OptimizeVideoPromptInput>(&state, request)
        },
        |request, stream| async move {
            let (identity, OptimizeVideoPromptInput { prompt_id, input }) =
                request.replace_payload(());
            let mut host = StreamHost {
                frames: worker_frames(stream),
            };
            let result = async {
                validate_request(&identity, VIDEO_PROMPT_OPTIMIZE_OPERATION)
                    .map_err(WorkerError::from)?;
                let user_id = identity
                    .principal
                    .require_user_id()
                    .map_err(WorkerError::from)?;
                VideoRecordApplication::new(database)
                    .optimize_video_prompt_with_host(
                        user_id,
                        identity.project_id,
                        prompt_id,
                        input,
                        &mut host,
                    )
                    .await
                    .map_err(callback_failure)
            }
            .await;
            let response = match result {
                Ok(outcome) => WorkerResponse::completed_for(&identity, outcome),
                Err(error) => WorkerResponse::failed_for(&identity, error),
            };
            if let Err(error) = host
                .send(VideoOptimizationWorkerFrame::Result(Box::new(response)))
                .await
            {
                tracing::debug!(%error, "视频提示词优化连接结束");
            }
        },
    )
    .await
}

struct StreamHost<S> {
    frames: Framed<S, LengthDelimitedCodec>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> StreamHost<S> {
    async fn send(&mut self, frame: impl Serialize) -> Result<(), AppError> {
        self.frames
            .send(serde_json::to_vec(&frame)?.into())
            .await
            .map_err(stream_error)
    }

    async fn model_output<O: DeserializeOwned>(&mut self) -> Result<O, AppError> {
        let frame = self
            .frames
            .next()
            .await
            .ok_or(AppError::Cancelled)?
            .map_err(stream_error)?;
        Ok(serde_json::from_slice(&frame)?)
    }

    async fn receive_model<T: DeserializeOwned>(
        &mut self,
        validator: &mut dyn VideoModelValidator,
    ) -> Result<(T, bool), AppError> {
        let mut validations = 0;
        let mut validated = false;
        loop {
            match self.model_output::<VideoPromptModelHostReply<T>>().await? {
                VideoPromptModelHostReply::Validate(raw) if validations < 2 => {
                    validations += 1;
                    let result = validator.validate(&raw).await.map_err(callback_failure);
                    validated = result.is_ok();
                    self.send(VideoPromptWorkerFrame::Validation(result))
                        .await?;
                }
                VideoPromptModelHostReply::Completed(output) if validated || validations == 0 => {
                    return Ok((output, validated));
                }
                _ => {
                    return Err(AppError::ConfigError(
                        "视频提示词 Host 返回了不匹配的模型消息".into(),
                    ));
                }
            }
        }
    }

    async fn validated_model<T: DeserializeOwned>(
        &mut self,
        validator: &mut dyn VideoModelValidator,
    ) -> Result<T, AppError> {
        let (result, validated) = self.receive_model(validator).await?;
        if !validated {
            return Err(AppError::ConfigError("Host 未校验视频提示词输出".into()));
        }
        Ok(result)
    }
}

#[async_trait::async_trait]
impl<S: AsyncRead + AsyncWrite + Unpin + Send> VideoPromptOptimizationHost for StreamHost<S> {
    async fn prepare(&mut self, input: ContextAwareJsonPromptDraft) -> Result<Value, AppError> {
        self.send(VideoOptimizationWorkerFrame::Prepare(Box::new(input)))
            .await?;
        match self.model_output().await? {
            VideoOptimizationHostFrame::Prepare(audit) => Ok(audit),
            _ => Err(unexpected_optimization_reply()),
        }
    }

    async fn begin(
        &mut self,
        input: UpsertWorkflowRunInput,
    ) -> Result<VideoPromptOptimizationRun, AppError> {
        self.send(VideoOptimizationWorkerFrame::Begin(Box::new(input)))
            .await?;
        match self.model_output().await? {
            VideoOptimizationHostFrame::Begin(run) => Ok(run),
            _ => Err(unexpected_optimization_reply()),
        }
    }

    async fn model(
        &mut self,
        validator: &mut dyn VideoPromptOptimizationValidator,
    ) -> Result<VideoPromptOptimizationModelOutput, AppError> {
        self.send(VideoOptimizationWorkerFrame::Model).await?;
        let mut validations = 0;
        loop {
            match self.model_output().await? {
                VideoOptimizationHostFrame::Validate(raw) if validations < 2 => {
                    validations += 1;
                    let result = validator.validate(&raw).await.map_err(callback_failure);
                    self.send(VideoOptimizationWorkerFrame::Validation(result))
                        .await?;
                }
                VideoOptimizationHostFrame::Model(output) => return Ok(output),
                _ => return Err(unexpected_optimization_reply()),
            }
        }
    }
}

fn unexpected_optimization_reply() -> AppError {
    AppError::ConfigError("视频提示词优化 Host 返回了不匹配的消息".into())
}

#[async_trait::async_trait]
impl<S: AsyncRead + AsyncWrite + Unpin + Send> FramePromptHost for StreamHost<S> {
    async fn model(
        &mut self,
        request: FramePromptModelRequest<'_>,
        validator: &mut dyn VideoModelValidator,
    ) -> Result<PreparedVideoPromptGenerationTrace, AppError> {
        self.send(VideoPromptWorkerFrame::Model(request)).await?;
        self.validated_model(validator).await
    }

    async fn progress(&mut self, update: FramePromptProgress) -> Result<(), AppError> {
        self.send(VideoPromptWorkerFrame::Progress(update)).await
    }
}

#[async_trait::async_trait]
impl<S: AsyncRead + AsyncWrite + Unpin + Send> FinalVideoPromptHost for StreamHost<S> {
    async fn model(
        &mut self,
        request: FinalVideoPromptModelRequest<'_>,
        validator: &mut dyn VideoModelValidator,
    ) -> Result<PreparedVideoPromptGenerationTrace, AppError> {
        self.send(VideoPromptWorkerFrame::FinalModel(request))
            .await?;
        self.validated_model(validator).await
    }
}

#[async_trait::async_trait]
impl<S: AsyncRead + AsyncWrite + Unpin + Send> SegmentPlanHost for StreamHost<S> {
    async fn render_rules(&mut self) -> Result<String, AppError> {
        self.send(VideoPromptWorkerFrame::SegmentPlan(
            SegmentPlanHostRequest::RenderRules,
        ))
        .await?;
        self.model_output().await
    }

    async fn prepare(
        &mut self,
        index: usize,
        call: VideoModelCall,
        validator: &mut dyn VideoModelValidator,
    ) -> Result<Option<String>, AppError> {
        self.send(VideoPromptWorkerFrame::SegmentPlan(
            SegmentPlanHostRequest::Prepare {
                index,
                call: Box::new(call),
            },
        ))
        .await?;
        let (raw, validated) = self.receive_model::<Option<String>>(validator).await?;
        if raw.is_some() != validated {
            return Err(AppError::ConfigError(
                "片段规划断点恢复结果与校验状态不一致".into(),
            ));
        }
        Ok(raw)
    }

    async fn generate(
        &mut self,
        index: usize,
        progress_start: u32,
        progress_end: u32,
        validator: &mut dyn VideoModelValidator,
    ) -> Result<String, AppError> {
        self.send(VideoPromptWorkerFrame::SegmentPlan(
            SegmentPlanHostRequest::Generate {
                index,
                progress_start,
                progress_end,
            },
        ))
        .await?;
        self.validated_model(validator).await
    }

    async fn save(
        &mut self,
        index: usize,
        artifacts: Value,
    ) -> Result<Option<PreparedVideoPromptGenerationTrace>, AppError> {
        self.send(VideoPromptWorkerFrame::SegmentPlan(
            SegmentPlanHostRequest::Save { index, artifacts },
        ))
        .await?;
        self.model_output().await
    }

    async fn progress(&mut self, update: SegmentPlanProgress) -> Result<(), AppError> {
        self.send(VideoPromptWorkerFrame::SegmentPlan(
            SegmentPlanHostRequest::Progress(update),
        ))
        .await?;
        self.model_output().await
    }
}

#[async_trait::async_trait]
impl<S: AsyncRead + AsyncWrite + Unpin + Send> InsertedSegmentHost for StreamHost<S> {
    async fn begin(&mut self, input: ClaimExclusiveWorkflowRunInput) -> Result<i64, AppError> {
        self.send(VideoPromptWorkerFrame::BeginInserted(Box::new(input)))
            .await?;
        self.model_output().await
    }

    async fn model(
        &mut self,
        call: PreparedVideoModelCall,
        validator: &mut dyn VideoModelValidator,
    ) -> Result<PreparedVideoPromptGenerationTrace, AppError> {
        self.send(VideoPromptWorkerFrame::InsertedModel(Box::new(call)))
            .await?;
        self.validated_model(validator).await
    }
}

fn stream_error(error: std::io::Error) -> AppError {
    AppError::ConfigError(format!("视频提示词跨进程连接失败：{error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn segment_restore_cannot_return_unvalidated_output() {
        for restored in [None, Some("raw".to_string())] {
            let (worker, host) = tokio::io::duplex(4096);
            let mut worker = StreamHost {
                frames: worker_frames(worker),
            };
            let mut host = worker_frames(host);
            let call = VideoModelCall {
                prompt_name: "chapter_video_segment_plan".into(),
                variables: Default::default(),
                context_manifest: a4n_llm_context::LlmContextManifest {
                    schema_version: 1,
                    packs: vec![],
                    dynamic_user_content: String::new(),
                    output_contract: None,
                },
                user_context: a4n_video_host_contract::prompt_context::PreparedVideoPromptContext {
                    instruction: String::new(),
                    payload: String::new(),
                },
                prompt_dependencies: vec![],
                fingerprint_extra: Value::Null,
                call_key: "video_segment_plan.shot.1".into(),
                call_order: 200,
                temperature: 0.35,
                checkpoint_context: "test".into(),
            };
            let mut validator = |_: &str| Ok(Value::Null);
            let send = async {
                let frame = host.next().await.unwrap().unwrap();
                assert!(matches!(
                    serde_json::from_slice::<VideoPromptWorkerFrame<'_>>(&frame).unwrap(),
                    VideoPromptWorkerFrame::SegmentPlan(SegmentPlanHostRequest::Prepare { .. })
                ));
                host.send(
                    serde_json::to_vec(&VideoPromptModelHostReply::Completed(restored.clone()))
                        .unwrap()
                        .into(),
                )
                .await
                .unwrap();
            };
            let (result, ()) = tokio::join!(
                SegmentPlanHost::prepare(&mut worker, 0, call, &mut validator),
                send
            );
            if restored.is_none() {
                assert!(result.unwrap().is_none());
            } else {
                assert!(matches!(result, Err(AppError::ConfigError(_))));
            }
        }
    }

    fn completed_trace() -> VideoPromptModelHostReply {
        VideoPromptModelHostReply::Completed(Box::new(PreparedVideoPromptGenerationTrace {
            prompt_name: "chapter_video_frame_prompts".into(),
            request_json: serde_json::json!({}),
            response_text: "corrected".into(),
            workflow_run_id: Some(1),
            usage_json: None,
        }))
    }

    #[tokio::test]
    async fn model_completion_requires_successful_worker_validation() {
        let (worker, host) = tokio::io::duplex(4096);
        let mut worker = StreamHost {
            frames: worker_frames(worker),
        };
        let mut host = worker_frames(host);
        let mut validator = |raw: &str| {
            if raw == "corrected" {
                Ok(serde_json::json!({"frame": 1}))
            } else {
                Err(AppError::InvalidArgument("invalid frame".into()))
            }
        };
        let send = async {
            host.send(
                serde_json::to_vec(&VideoPromptModelHostReply::<()>::Validate("invalid".into()))
                    .unwrap()
                    .into(),
            )
            .await
            .unwrap();
            let reply = host.next().await.unwrap().unwrap();
            assert!(matches!(
                serde_json::from_slice::<VideoPromptWorkerFrame<'_>>(&reply).unwrap(),
                VideoPromptWorkerFrame::Validation(Err(_))
            ));
            host.send(
                serde_json::to_vec(&VideoPromptModelHostReply::<()>::Validate(
                    "corrected".into(),
                ))
                .unwrap()
                .into(),
            )
            .await
            .unwrap();
            let reply = host.next().await.unwrap().unwrap();
            assert!(matches!(
                serde_json::from_slice::<VideoPromptWorkerFrame<'_>>(&reply).unwrap(),
                VideoPromptWorkerFrame::Validation(Ok(_))
            ));
            host.send(serde_json::to_vec(&completed_trace()).unwrap().into())
                .await
                .unwrap();
        };
        let (result, ()) = tokio::join!(
            worker.validated_model::<PreparedVideoPromptGenerationTrace>(&mut validator),
            send
        );
        assert_eq!(result.unwrap().response_text, "corrected");

        let (worker, host) = tokio::io::duplex(4096);
        let mut worker = StreamHost {
            frames: worker_frames(worker),
        };
        let mut host = worker_frames(host);
        host.send(serde_json::to_vec(&completed_trace()).unwrap().into())
            .await
            .unwrap();
        assert!(matches!(
            worker
                .validated_model::<PreparedVideoPromptGenerationTrace>(&mut validator)
                .await,
            Err(AppError::ConfigError(_))
        ));
    }
}
