use std::borrow::Cow;

use a4n_error::AppError;
use a4n_video_host_contract::{
    final_prompt::{
        FinalVideoPromptHost, FinalVideoPromptModelOutput, FinalVideoPromptModelRequest,
    },
    frame_generation::{
        FramePromptHost, FramePromptModelOutput, FramePromptModelRequest, FramePromptProgress,
    },
    preparation::{PreparedVideoPromptMaterials, VideoPreparationPort},
    prompt_optimization::{
        BeginVideoPromptOptimization, VideoPromptOptimizationHost,
        VideoPromptOptimizationModelOutput, VideoPromptOptimizationRequest,
        VideoPromptOptimizationRun, VideoPromptOptimizationValidator,
    },
    segment_plan::{SegmentPlanHost, SegmentPlanHostReply, SegmentPlanHostRequest},
};
use a4n_video_record_worker_contract::{
    OptimizeVideoPromptInput, VIDEO_PROMPT_GENERATE_OPERATION, VIDEO_PROMPT_OPTIMIZE_OPERATION,
    VideoOptimizationHostFrame, VideoOptimizationWorkerFrame, VideoPromptGenerationRequest,
    VideoPromptWorkerFrame, WorkerResponse,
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
                sent_materials: false,
            };
            let result = async {
                validate_request(&identity, VIDEO_PROMPT_GENERATE_OPERATION)?;
                let user_id = identity.principal.require_user_id()?;
                let (project_id, chapter_id, run_id) = match &input {
                    VideoPromptGenerationRequest::Frame(input) => {
                        (input.project_id, input.chapter_id, input.workflow_run_id)
                    }
                    VideoPromptGenerationRequest::Final(input) => {
                        (input.project_id, input.chapter_id, input.workflow_run_id)
                    }
                    VideoPromptGenerationRequest::SegmentPlan(input) => {
                        (input.project_id, input.chapter_id, input.workflow_run_id)
                    }
                };
                validate_required_project_scope(&identity, project_id)?;
                WorkerFailure::require_positive_id(chapter_id, "chapter_id")?;
                WorkerFailure::require_positive_id(run_id, "workflow_run_id")?;
                let app = VideoRecordApplication::new(database);
                match input {
                    VideoPromptGenerationRequest::Frame(input) => {
                        app.generate_frame_prompt(user_id, input, &mut host).await
                    }
                    VideoPromptGenerationRequest::Final(input) => app
                        .generate_final_video_prompt(user_id, input, &mut host)
                        .await
                        .map(|row| vec![row]),
                    VideoPromptGenerationRequest::SegmentPlan(input) => {
                        app.generate_video_segment_plan(user_id, input, &mut host)
                            .await
                    }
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
                sent_materials: false,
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
    sent_materials: bool,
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
}

#[async_trait::async_trait]
impl<S: AsyncRead + AsyncWrite + Unpin + Send> VideoPromptOptimizationHost for StreamHost<S> {
    async fn prepare(&mut self, input: VideoPromptOptimizationRequest) -> Result<Value, AppError> {
        self.send(VideoOptimizationWorkerFrame::Prepare(Box::new(input)))
            .await?;
        match self.model_output().await? {
            VideoOptimizationHostFrame::Prepare(audit) => Ok(audit),
            _ => Err(unexpected_optimization_reply()),
        }
    }

    async fn begin(
        &mut self,
        input: BeginVideoPromptOptimization,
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
        materials: &PreparedVideoPromptMaterials,
    ) -> Result<FramePromptModelOutput, AppError> {
        let initial_materials = (!self.sent_materials).then_some(Cow::Borrowed(materials));
        self.send(VideoPromptWorkerFrame::Model {
            request,
            materials: initial_materials,
        })
        .await?;
        self.sent_materials = true;
        self.model_output().await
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
    ) -> Result<FinalVideoPromptModelOutput, AppError> {
        self.send(VideoPromptWorkerFrame::FinalModel(request))
            .await?;
        self.model_output().await
    }
}

#[async_trait::async_trait]
impl<S: AsyncRead + AsyncWrite + Unpin + Send> SegmentPlanHost for StreamHost<S> {
    async fn step(
        &mut self,
        request: SegmentPlanHostRequest<'_>,
    ) -> Result<SegmentPlanHostReply, AppError> {
        self.send(VideoPromptWorkerFrame::SegmentPlan(request))
            .await?;
        self.model_output().await
    }
}

fn stream_error(error: std::io::Error) -> AppError {
    AppError::ConfigError(format!("视频提示词跨进程连接失败：{error}"))
}
