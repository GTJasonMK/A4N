use std::{
    collections::HashMap,
    sync::atomic::{AtomicU64, Ordering},
};

use a4n_api_contract::{
    image::GeneratedImageSummary,
    manga::{
        MangaGenerationEvent, MangaModelOutput, MangaPageImageJob, MangaPromptOptimizationDraft,
    },
};
use a4n_error::AppError;
use a4n_manga_record_worker_contract::{
    MANGA_PIPELINE_REQUEST_OPERATION, MangaHostCall, MangaHostFrame, MangaHostReply,
    MangaModelAction, MangaPipelineRequest, MangaPipelineResult, MangaPreparedPreviewCall,
    MangaPreviewCallRequest, MangaPromptRequest, MangaWorkerFrame, WorkerEnvelope, WorkerResponse,
};
use a4n_worker_contract::WorkerError;
use a4n_worker_runtime::{
    accept_worker_stream, callback_failure, worker_frames, write_worker_frames,
};
use axum::{
    Json,
    extract::{FromRequest, Request, State},
    response::{IntoResponse, Response},
};
use futures::StreamExt;
use serde_json::Value;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::mpsc,
};
use tokio_util::sync::CancellationToken;

use super::{WorkerState, protocol::validate_request};

pub(crate) fn callback_app_error(error: WorkerError) -> AppError {
    a4n_worker_runtime::callback_app_error(error, "执行漫画 Host 回调")
}

pub(super) async fn pipeline_request(
    State(state): State<WorkerState>,
    request: Request,
) -> Response {
    accept_worker_stream(
        request,
        |headers| state.authorized(headers),
        |request| async move {
            Json::<WorkerEnvelope<MangaPipelineRequest>>::from_request(request, &())
                .await
                .map(|Json(input)| input)
                .map_err(IntoResponse::into_response)
        },
        {
            let state = state.clone();
            move |request, stream| async move {
                if let Err(error) = serve_pipeline(state, request, stream).await {
                    tracing::debug!(%error, "漫画流水线连接结束");
                }
            }
        },
    )
    .await
}

async fn serve_pipeline<S: AsyncRead + AsyncWrite + Unpin>(
    state: WorkerState,
    request: WorkerEnvelope<MangaPipelineRequest>,
    stream: S,
) -> Result<(), AppError> {
    let (writer, reader) = worker_frames(stream).split();
    let (frames, outgoing) = mpsc::unbounded_channel();
    let write = async {
        write_worker_frames(writer, outgoing)
            .await
            .map_err(stream_error)
    };
    tokio::try_join!(dispatch_pipeline(state, request, reader, frames), write)?;
    Ok(())
}

async fn dispatch_pipeline(
    state: WorkerState,
    request: WorkerEnvelope<MangaPipelineRequest>,
    mut reader: impl futures::Stream<Item = Result<bytes::BytesMut, std::io::Error>> + Unpin,
    frames: mpsc::UnboundedSender<MangaWorkerFrame>,
) -> Result<(), AppError> {
    let (outgoing, mut receiver) = mpsc::unbounded_channel();
    let host = MangaHost::new(outgoing);
    let (identity, input) = request.replace_payload(());
    let command = async {
        validate_request(&identity, MANGA_PIPELINE_REQUEST_OPERATION)?;
        if let Some(project_id) = input.project_id() {
            identity.require_project_scope(project_id)?;
        }
        let user_id = identity.principal.require_user_id()?;
        match input {
            MangaPipelineRequest::Inspect(input) => state
                .inspect(user_id, input, &host)
                .await
                .map_err(Into::into),
            MangaPipelineRequest::Run(input) => state
                .run_pipeline(user_id, input, &host)
                .await
                .map(MangaPipelineResult::Generated)
                .map_err(callback_failure),
            MangaPipelineRequest::Optimize(input) => state
                .optimize_prompt(user_id, identity.project_id, input, &host)
                .await
                .map(|summary| MangaPipelineResult::Optimized(Box::new(summary))),
        }
    };
    tokio::pin!(command);
    let mut pending = HashMap::<u64, mpsc::UnboundedSender<MangaHostFrame>>::new();
    loop {
        tokio::select! {
            biased;
            Some(outbound) = receiver.recv() => {
                let frame = match outbound {
                    Outgoing::Call { id, request, reply } => {
                        pending.insert(id, reply);
                        MangaWorkerFrame::Call { id, request }
                    }
                    Outgoing::Frame(frame) => frame,
                };
                frames.send(frame).map_err(|_| closed())?;
            }
            reply = reader.next() => {
                let bytes = reply.ok_or_else(closed)?.map_err(stream_error)?;
                let frame: MangaHostFrame = serde_json::from_slice(&bytes)?;
                let sender = match &frame {
                    MangaHostFrame::Cancel => {
                        host.cancellation.cancel();
                        continue;
                    }
                    MangaHostFrame::Reply { id, .. } => pending.remove(id),
                    MangaHostFrame::ModelPrepared { id, .. }
                    | MangaHostFrame::Validate { id, .. }
                    | MangaHostFrame::Delta { id, .. }
                    | MangaHostFrame::ImageProgress { id, .. } => pending.get(id).cloned(),
                }.ok_or_else(|| AppError::ConfigError("漫画 Host 返回了未知调用的消息".into()))?;
                sender.send(frame).map_err(|_| closed())?;
            }
            result = &mut command => {
                // The last poll of the operation can enqueue a progress event before returning.
                while let Ok(outbound) = receiver.try_recv() {
                    let Outgoing::Frame(frame) = outbound else {
                        return Err(AppError::ConfigError("漫画流水线结束时仍有未发送的 Host 调用".into()));
                    };
                    frames.send(frame).map_err(|_| closed())?;
                }
                let response = match result {
                    Ok(output) => WorkerResponse::completed_for(&identity, output),
                    Err(error) => WorkerResponse::failed_for(&identity, error),
                };
                let frame = MangaWorkerFrame::Result(response);
                frames.send(frame).map_err(|_| closed())?;
                return Ok(());
            }
        }
    }
}

enum Outgoing {
    Call {
        id: u64,
        request: MangaHostCall,
        reply: mpsc::UnboundedSender<MangaHostFrame>,
    },
    Frame(MangaWorkerFrame),
}

pub(crate) struct MangaHost {
    outgoing: mpsc::UnboundedSender<Outgoing>,
    next_id: AtomicU64,
    cancellation: CancellationToken,
}

impl MangaHost {
    fn new(outgoing: mpsc::UnboundedSender<Outgoing>) -> Self {
        Self {
            outgoing,
            next_id: AtomicU64::new(1),
            cancellation: CancellationToken::new(),
        }
    }
    pub(crate) fn cancellation(&self) -> &CancellationToken {
        &self.cancellation
    }

    pub(crate) fn event(&self, event: MangaGenerationEvent) {
        let _ = self.send(MangaWorkerFrame::Event(event));
    }

    fn send(&self, frame: MangaWorkerFrame) -> Result<(), AppError> {
        self.outgoing
            .send(Outgoing::Frame(frame))
            .map_err(|_| closed())
    }

    fn call(
        &self,
        request: MangaHostCall,
    ) -> Result<(u64, mpsc::UnboundedReceiver<MangaHostFrame>), AppError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (reply, receiver) = mpsc::unbounded_channel();
        self.outgoing
            .send(Outgoing::Call { id, request, reply })
            .map_err(|_| closed())?;
        Ok((id, receiver))
    }

    async fn request(&self, request: MangaHostCall) -> Result<MangaHostReply, AppError> {
        let (_, mut replies) = self.call(request)?;
        match replies.recv().await.ok_or_else(closed)? {
            MangaHostFrame::Reply { result, .. } => result.map_err(callback_app_error),
            _ => Err(wrong_reply()),
        }
    }

    pub(crate) async fn validate_prompt(
        &self,
        name: &str,
        definition: bool,
    ) -> Result<(), AppError> {
        match self
            .request(MangaHostCall::ValidatePrompt(MangaPromptRequest {
                name: name.into(),
                definition,
            }))
            .await?
        {
            MangaHostReply::PromptValid => Ok(()),
            _ => Err(wrong_reply()),
        }
    }

    pub(crate) async fn prepare_call(
        &self,
        draft: MangaPreviewCallRequest,
    ) -> Result<MangaPreparedPreviewCall, AppError> {
        match self.request(MangaHostCall::PrepareCall(draft)).await? {
            MangaHostReply::CallPrepared(prepared) => Ok(prepared),
            _ => Err(wrong_reply()),
        }
    }

    pub(crate) async fn prompt_fingerprint(&self) -> Result<Value, AppError> {
        match self.request(MangaHostCall::PromptFingerprint).await? {
            MangaHostReply::PromptFingerprint(fingerprint) => Ok(fingerprint),
            _ => Err(wrong_reply()),
        }
    }

    pub(crate) async fn prepare_model(
        &self,
        draft: MangaPreviewCallRequest,
    ) -> Result<(Value, MangaPendingModel<'_>), AppError> {
        let (workflow_run_id, fingerprint, pending) = self
            .pending_model(MangaHostCall::PrepareCall(draft))
            .await?;
        if workflow_run_id.is_some() {
            return Err(wrong_reply());
        }
        Ok((fingerprint, pending))
    }

    pub(crate) async fn prepare_optimization(
        &self,
        draft: MangaPromptOptimizationDraft,
    ) -> Result<(i64, Value, MangaPendingModel<'_>), AppError> {
        let (workflow_run_id, fingerprint, pending) = self
            .pending_model(MangaHostCall::OptimizePrompt(draft))
            .await?;
        Ok((
            workflow_run_id.ok_or_else(wrong_reply)?,
            fingerprint,
            pending,
        ))
    }

    async fn pending_model(
        &self,
        request: MangaHostCall,
    ) -> Result<(Option<i64>, Value, MangaPendingModel<'_>), AppError> {
        let (id, mut replies) = self.call(request)?;
        match replies.recv().await.ok_or_else(closed)? {
            MangaHostFrame::ModelPrepared {
                workflow_run_id,
                input_fingerprint,
                ..
            } => Ok((
                workflow_run_id,
                input_fingerprint,
                MangaPendingModel {
                    host: self,
                    id,
                    replies,
                },
            )),
            MangaHostFrame::Reply {
                result: Err(error), ..
            } => Err(callback_app_error(error)),
            _ => Err(wrong_reply()),
        }
    }

    pub(crate) async fn generate_image(
        &self,
        job: MangaPageImageJob,
        progress: impl Fn(u32, u32, &str),
    ) -> Result<GeneratedImageSummary, AppError> {
        let (_, mut replies) = self.call(MangaHostCall::GenerateImage(Box::new(job)))?;
        while let Some(frame) = replies.recv().await {
            match frame {
                MangaHostFrame::ImageProgress {
                    current,
                    total,
                    message,
                    ..
                } => progress(current, total, &message),
                MangaHostFrame::Reply { result, .. } => {
                    return match result.map_err(callback_app_error)? {
                        MangaHostReply::ImageGenerated(image) => Ok(image),
                        _ => Err(wrong_reply()),
                    };
                }
                _ => return Err(wrong_reply()),
            }
        }
        Err(closed())
    }
}

pub(crate) struct MangaPendingModel<'a> {
    host: &'a MangaHost,
    id: u64,
    replies: mpsc::UnboundedReceiver<MangaHostFrame>,
}

impl MangaPendingModel<'_> {
    pub(crate) async fn complete(
        mut self,
        generate: bool,
        mut validate: impl FnMut(&str) -> Result<Value, AppError>,
        delta: impl Fn(&str),
    ) -> Result<Option<MangaModelOutput>, AppError> {
        let action = if generate {
            MangaModelAction::Generate
        } else {
            MangaModelAction::Skip
        };
        self.host.send(MangaWorkerFrame::ModelAction {
            id: self.id,
            action,
        })?;
        while let Some(frame) = self.replies.recv().await {
            match frame {
                MangaHostFrame::Validate { output, .. } if generate => {
                    self.host.send(MangaWorkerFrame::ModelAction {
                        id: self.id,
                        action: MangaModelAction::Validation(
                            validate(&output).map_err(callback_failure),
                        ),
                    })?;
                }
                MangaHostFrame::Delta { delta: text, .. } if generate => delta(&text),
                MangaHostFrame::Reply { result, .. } => {
                    return match result.map_err(callback_app_error)? {
                        MangaHostReply::ModelSkipped if !generate => Ok(None),
                        MangaHostReply::ModelGenerated(output) if generate => Ok(Some(output)),
                        _ => Err(wrong_reply()),
                    };
                }
                _ => return Err(wrong_reply()),
            }
        }
        Err(closed())
    }
}

#[cfg(test)]
pub(crate) fn test_host() -> (
    MangaHost,
    impl FnMut() -> Vec<a4n_service_protocol::ProgressEvent>,
) {
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let host = MangaHost::new(sender);
    let events = move || {
        let mut events = Vec::new();
        while let Ok(outgoing) = receiver.try_recv() {
            match outgoing {
                Outgoing::Frame(MangaWorkerFrame::Event(MangaGenerationEvent::Progress(event))) => {
                    events.push(event);
                }
                _ => panic!("unexpected frame in progress test"),
            }
        }
        events
    };
    (host, events)
}

fn closed() -> AppError {
    AppError::ConfigError("漫画流水线连接已关闭".into())
}

fn wrong_reply() -> AppError {
    AppError::ConfigError("漫画 Host 回调响应类型不匹配".into())
}

fn stream_error(error: std::io::Error) -> AppError {
    AppError::ConfigError(format!("漫画跨进程连接失败：{error}"))
}

#[cfg(test)]
#[tokio::test]
async fn model_checkpoint_reuse_closes_the_call_without_request_echo() {
    let (outgoing, mut frames) = mpsc::unbounded_channel();
    let host = MangaHost::new(outgoing);
    let worker = async {
        let (fingerprint, pending) = host
            .prepare_model(MangaPreviewCallRequest {
                prompt_name: "manga_preprocessing_facts".into(),
                workflow_run_id: Some(7),
                call_key: "manga_pipeline:1:manga_preprocessing_facts:v1".into(),
                call_order: 0,
                user_content: a4n_llm_context::LlmContextManifest {
                    schema_version: a4n_llm_context::CONTEXT_MANIFEST_SCHEMA_VERSION,
                    packs: Vec::new(),
                    dynamic_user_content: "原文".into(),
                    output_contract: None,
                },
                temperature: 0.3,
            })
            .await
            .unwrap();
        assert_eq!(fingerprint["project_id"], 3);
        assert!(
            pending
                .complete(false, |_| unreachable!(), |_| unreachable!())
                .await
                .unwrap()
                .is_none()
        );
    };
    let server = async {
        let Outgoing::Call {
            id,
            request: MangaHostCall::PrepareCall(_),
            reply,
        } = frames.recv().await.unwrap()
        else {
            panic!("expected model preparation");
        };
        reply
            .send(MangaHostFrame::ModelPrepared {
                id,
                workflow_run_id: None,
                input_fingerprint: serde_json::json!({"project_id": 3}),
            })
            .unwrap();
        let Outgoing::Frame(MangaWorkerFrame::ModelAction {
            id: action_id,
            action: MangaModelAction::Skip,
        }) = frames.recv().await.unwrap()
        else {
            panic!("expected a skip decision");
        };
        assert_eq!(action_id, id);
        reply
            .send(MangaHostFrame::Reply {
                id,
                result: Ok(MangaHostReply::ModelSkipped),
            })
            .unwrap();
    };
    tokio::join!(worker, server);
}
