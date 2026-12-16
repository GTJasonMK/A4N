use a4n_domain::galgame::GalgamePipelineStartStage;
use a4n_error::AppError;
use a4n_galgame_host_contract::{
    pipeline::{
        GALGAME_PIPELINE_RUN_OPERATION, GalgameModelStageRequest, GalgamePipelineHostFrame,
        GalgamePipelineWorkerFrame, GalgameTextRunRequest, GalgameTextRunResult,
    },
    records::GALGAME_RECORD_WORKER_ID,
};
use a4n_worker_contract::{WorkerEnvelope, WorkerFailure, WorkerResponse};
use a4n_worker_db_adapter::map_app_error;
use a4n_worker_runtime::{accept_worker_stream, worker_frames};
use axum::{
    Json,
    extract::{FromRequest, Request, State},
    response::{IntoResponse, Response},
};
use futures::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::codec::{Framed, LengthDelimitedCodec};

use crate::{GalgameRecordWorker, pipeline_execution::PipelineWorkerHost};

pub(super) async fn run(State(worker): State<GalgameRecordWorker>, request: Request) -> Response {
    accept_worker_stream(
        request,
        |headers| worker.authorized(headers),
        |request| async move {
            Json::<WorkerEnvelope<GalgameTextRunRequest>>::from_request(request, &())
                .await
                .map(|Json(value)| value)
                .map_err(IntoResponse::into_response)
        },
        {
            let worker = worker.clone();
            move |request: WorkerEnvelope<GalgameTextRunRequest>, stream| async move {
                let (identity, input) = request.replace_payload(());
                let mut host = PipelineStream(worker_frames(stream));
                let result = async {
                    identity.validate_worker_command(
                        GALGAME_PIPELINE_RUN_OPERATION,
                        GALGAME_RECORD_WORKER_ID,
                        "Galgame record worker",
                    )?;
                    let user_id = identity.principal.require_user_id()?;
                    identity.require_project_scope(input.project_id())?;
                    match input {
                        GalgameTextRunRequest::Pipeline(input) => worker
                            .run_pipeline(user_id, &input, &mut host)
                            .await
                            .map(GalgameTextRunResult::Script),
                        GalgameTextRunRequest::RegenerateScene(input) => worker
                            .regenerate_scene(user_id, input, &mut host)
                            .await
                            .map(GalgameTextRunResult::RegeneratedScene),
                    }
                    .map_err(map_app_error)
                }
                .await;
                let response = match result {
                    Ok(payload) => WorkerResponse::completed_for(&identity, payload),
                    Err(error) => WorkerResponse::failed_for(&identity, error.into()),
                };
                if let Err(error) = host
                    .send(GalgamePipelineWorkerFrame::Completed(response))
                    .await
                {
                    tracing::debug!(%error, "Galgame 文本管线连接结束");
                }
            }
        },
    )
    .await
}

struct PipelineStream<S>(Framed<S, LengthDelimitedCodec>);

impl<S: AsyncRead + AsyncWrite + Unpin> PipelineStream<S> {
    async fn send(&mut self, frame: GalgamePipelineWorkerFrame) -> Result<(), AppError> {
        self.0.send(serde_json::to_vec(&frame)?.into()).await?;
        Ok(())
    }

    async fn receive(&mut self) -> Result<GalgamePipelineHostFrame, AppError> {
        let frame = self.0.next().await.ok_or(AppError::Cancelled)??;
        Ok(serde_json::from_slice(&frame)?)
    }

    async fn call(&mut self, frame: GalgamePipelineWorkerFrame) -> Result<(), AppError> {
        self.send(frame).await?;
        match self.receive().await? {
            GalgamePipelineHostFrame::Acknowledged => Ok(()),
            GalgamePipelineHostFrame::Validate(_) => Err(AppError::ConfigError(
                "Galgame Host 返回了错误的回调响应".into(),
            )),
        }
    }
}

#[async_trait::async_trait]
impl<S: AsyncRead + AsyncWrite + Unpin + Send> PipelineWorkerHost for PipelineStream<S> {
    async fn adapt_chapter(&mut self, chapter_id: i64) -> Result<(), AppError> {
        self.call(GalgamePipelineWorkerFrame::AdaptChapter(chapter_id))
            .await
    }

    async fn adapt_synced_chapter(
        &mut self,
        chapter_id: i64,
        previous_plan_id: i64,
    ) -> Result<(), AppError> {
        self.call(GalgamePipelineWorkerFrame::AdaptSyncedChapter {
            chapter_id,
            previous_plan_id,
        })
        .await
    }

    async fn progress(
        &mut self,
        stage: GalgamePipelineStartStage,
        message: &str,
    ) -> Result<(), AppError> {
        self.call(GalgamePipelineWorkerFrame::Progress {
            stage,
            message: message.into(),
        })
        .await
    }

    async fn set_model_context(&mut self, marked_projection: Value) -> Result<(), AppError> {
        self.call(GalgamePipelineWorkerFrame::ModelContext(marked_projection))
            .await
    }

    async fn model_stage(
        &mut self,
        request: GalgameModelStageRequest,
        validate: &mut (dyn FnMut(Value) -> Result<Value, AppError> + Send),
    ) -> Result<(), AppError> {
        self.send(GalgamePipelineWorkerFrame::ModelStage(request))
            .await?;
        loop {
            match self.receive().await? {
                GalgamePipelineHostFrame::Acknowledged => return Ok(()),
                GalgamePipelineHostFrame::Validate(value) => {
                    let output = validate(value).map_err(|error| {
                        match error {
                            AppError::Serialization(error) => {
                                WorkerFailure::invalid_request(error.to_string())
                            }
                            other => map_app_error(other),
                        }
                        .into()
                    });
                    self.send(GalgamePipelineWorkerFrame::Validation(output))
                        .await?;
                }
            }
        }
    }
}
