use std::{collections::HashMap, time::Duration};

use a4n_api_contract::{
    manga::{
        MangaModelCall, MangaModelOutputValidator, MangaPagePromptSummary,
        MangaPipelineGenerationHost, MangaPipelineRunInput, MangaPromptOptimizationHost,
        OptimizeMangaPromptInput,
    },
    prompt::PromptRenderPort,
};
use a4n_error::AppError;
use a4n_manga_record_worker_contract::{
    MANGA_PIPELINE_REQUEST_OPERATION, MangaHostCall, MangaHostFrame, MangaHostReply,
    MangaModelAction, MangaPipelineRequest, MangaPipelineResult, MangaPreparedPreviewCall,
    MangaWorkerFrame,
};
use a4n_worker_client::{
    user_principal_with_scope, validate_command_response, worker_response_payload,
};
use a4n_worker_contract::{WorkerEnvelope, WorkerError};
use a4n_worker_runtime::{callback_failure, worker_frames, write_worker_frames};
use futures::{Stream, StreamExt, stream::FuturesUnordered};
use serde_json::Value;
use tokio::sync::{Mutex, mpsc};

use super::MangaRpcClient;
use crate::rpc::map_worker_response_error_for_worker;

mod model_request;
use model_request::{manga_pipeline_prompt_fingerprint, prepare_manga_llm_call, prompt_definition};

fn callback_app_error(error: WorkerError) -> AppError {
    a4n_worker_runtime::callback_app_error(error, "执行漫画 Host 回调")
}

impl MangaRpcClient {
    pub(super) async fn pipeline_request(
        &self,
        user_id: i64,
        request: MangaPipelineRequest,
        renderer: &dyn PromptRenderPort,
        host: Option<&dyn MangaPipelineGenerationHost>,
    ) -> Result<MangaPipelineResult, AppError> {
        let run = match (&request, host) {
            (MangaPipelineRequest::Run(input), Some(host)) => Some((input, host)),
            (MangaPipelineRequest::Inspect(_), None) => None,
            _ => {
                return Err(AppError::ConfigError(
                    "漫画流水线请求缺少对应 Host 权限".into(),
                ));
            }
        };
        let project_id = request
            .project_id()
            .ok_or_else(|| AppError::ConfigError("漫画流水线请求缺少项目".into()))?;
        self.stream_request(
            user_id,
            &request,
            MangaSession::Pipeline {
                project_id,
                renderer,
                run,
            },
        )
        .await
    }

    pub(super) async fn optimize_record_prompt(
        &self,
        user_id: i64,
        input: OptimizeMangaPromptInput,
        host: &dyn MangaPromptOptimizationHost,
    ) -> Result<MangaPagePromptSummary, AppError> {
        match self
            .stream_request(
                user_id,
                &MangaPipelineRequest::Optimize(input),
                MangaSession::Optimization(host),
            )
            .await?
        {
            MangaPipelineResult::Optimized(summary) => Ok(*summary),
            _ => Err(AppError::ConfigError(
                "漫画 Worker 返回了错误的优化结果类型".into(),
            )),
        }
    }

    async fn stream_request(
        &self,
        user_id: i64,
        request: &MangaPipelineRequest,
        session: MangaSession<'_>,
    ) -> Result<MangaPipelineResult, AppError> {
        let operation = MANGA_PIPELINE_REQUEST_OPERATION;
        let project_id = request.project_id();
        let principal =
            user_principal_with_scope(user_id, project_id, "user_id 和 project_id 必须大于 0")?;
        let (transport, envelope) = self
            .rpc
            .resolve_command(principal, project_id, operation, false)?;
        let stream = transport
            .encode_command(operation, envelope.clone(), request)
            .map_err(|error| self.rpc.command_error(error))?
            .open_stream()
            .await
            .map_err(|error| self.rpc.command_error(error))?;
        let (writer, reader) = worker_frames(stream).split();
        let (sender, frames) = mpsc::unbounded_channel();
        let write = async {
            write_worker_frames(writer, frames)
                .await
                .map_err(stream_error)
        };
        let reader = read_pipeline(
            reader,
            sender,
            &envelope,
            user_id,
            session,
            transport.request_timeout(),
        );
        let (result, ()) = tokio::try_join!(reader, write)?;
        Ok(result)
    }
}

type RunHost<'a> = (
    &'a MangaPipelineRunInput,
    &'a dyn MangaPipelineGenerationHost,
);
#[derive(Clone, Copy)]
enum MangaSession<'a> {
    Pipeline {
        project_id: i64,
        renderer: &'a dyn PromptRenderPort,
        run: Option<RunHost<'a>>,
    },
    Optimization(&'a dyn MangaPromptOptimizationHost),
}

async fn read_pipeline(
    mut reader: impl Stream<Item = std::io::Result<bytes::BytesMut>> + Unpin,
    sender: mpsc::UnboundedSender<MangaHostFrame>,
    envelope: &WorkerEnvelope<()>,
    user_id: i64,
    session: MangaSession<'_>,
    worker_timeout: Duration,
) -> Result<MangaPipelineResult, AppError> {
    let mut callbacks = FuturesUnordered::new();
    let mut replies = HashMap::<u64, mpsc::UnboundedSender<MangaModelAction>>::new();
    let mut cancelling = false;
    let (run, optimization) = match session {
        MangaSession::Pipeline { run, .. } => (run, false),
        MangaSession::Optimization(_) => (None, true),
    };
    loop {
        let wait_for_callback = run.is_some() || (optimization && !callbacks.is_empty());
        tokio::select! {
            biased;
            _ = async {
                if let Some((_, host)) = run {
                    host.cancel_token().cancelled().await;
                }
            }, if run.is_some() && !cancelling => {
                cancelling = true;
                send(&sender, MangaHostFrame::Cancel)?;
            }
            Some((id, result)) = callbacks.next(), if !callbacks.is_empty() => {
                let result: Result<MangaHostReply, AppError> = result;
                replies.remove(&id);
                send(&sender, MangaHostFrame::Reply { id, result: result.map_err(callback_failure) })?;
            }
            input = async {
                if wait_for_callback {
                    Ok(reader.next().await)
                } else {
                    tokio::time::timeout(worker_timeout, reader.next()).await
                        .map_err(|_| AppError::Timeout("等待漫画 Worker 响应超时".into()))
                }
            } => {
                let frame = input?.ok_or_else(closed)?.map_err(stream_error)?;
                match serde_json::from_slice::<MangaWorkerFrame>(&frame)? {
                    MangaWorkerFrame::Call { id, request } => {
                        if id == 0 || replies.contains_key(&id) || replies.len() >= 8 {
                            return Err(AppError::ConfigError("漫画 Worker 回调编号重复或并发超出范围".into()));
                        }
                        let (response, verdicts) = mpsc::unbounded_channel();
                        replies.insert(id, response);
                        // Retain the workflow ID even if the worker disconnects during registration.
                        let prepared_optimization = match (session, &request) {
                            (MangaSession::Optimization(host), MangaHostCall::OptimizePrompt(draft)) => {
                                Some(host.prepare(draft).await)
                            }
                            _ => None,
                        };
                        let sender = &sender;
                        callbacks.push(async move {
                            (id, serve_callback(request, user_id, session, id, sender, verdicts, prepared_optimization, worker_timeout).await)
                        });
                    }
                    MangaWorkerFrame::ModelAction { id, action } => {
                        replies.get(&id).ok_or_else(|| AppError::ConfigError("漫画 Worker 返回了未知调用的操作".into()))?
                            .send(action).map_err(|_| closed())?;
                    }
                    MangaWorkerFrame::Event(event) => {
                        let (_, host) = authorized_run(run)?;
                        host.publish(event)?;
                    }
                    MangaWorkerFrame::Result(response) => {
                        validate_command_response(&envelope.request_id, &envelope.trace_id, &response)
                            .map_err(|error| AppError::ConfigError(error.to_string()))?;
                        if response.operation.operation_id != envelope.operation_id || !callbacks.is_empty() {
                            return Err(AppError::ConfigError("漫画 Worker 返回了不匹配或过早的流水线结果".into()));
                        }
                        return worker_response_payload(response, super::MANGA_RECORD_WORKER_ID, Some(&envelope.operation_id), |error| {
                            if run.is_some() || optimization {
                                return callback_app_error(error.clone());
                            }
                            map_worker_response_error_for_worker(error, super::MANGA_RECORD_WORKER_ID, &envelope.operation_id)
                        });
                    }
                }
            }
        }
    }
}

async fn serve_callback(
    request: MangaHostCall,
    user_id: i64,
    session: MangaSession<'_>,
    id: u64,
    frames: &mpsc::UnboundedSender<MangaHostFrame>,
    verdicts: mpsc::UnboundedReceiver<MangaModelAction>,
    prepared_optimization: Option<Result<(i64, MangaModelCall), AppError>>,
    worker_timeout: Duration,
) -> Result<MangaHostReply, AppError> {
    let (project_id, renderer, run) = match session {
        MangaSession::Pipeline {
            project_id,
            renderer,
            run,
        } => (project_id, renderer, run),
        MangaSession::Optimization(host) => {
            let (run_id, call) = prepared_optimization.ok_or_else(|| {
                AppError::Forbidden("漫画提示词优化收到无关的 Host 回调".into())
            })??;
            let Some(validator) = model_decision(
                id,
                frames,
                verdicts,
                Some(run_id),
                call.input_fingerprint.clone(),
                Some(worker_timeout),
            )
            .await?
            else {
                return Ok(MangaHostReply::ModelSkipped);
            };
            return host
                .run_model(run_id, call, &validator)
                .await
                .map(MangaHostReply::ModelGenerated);
        }
    };
    match request {
        MangaHostCall::ValidatePrompt(prompt) => {
            let key = prompt_definition(&prompt.name)?.assembly_key;
            let variables = Default::default();
            if prompt.definition {
                renderer
                    .render_request_definition(key, &prompt.name, &variables, Some(project_id))
                    .await?;
            } else {
                renderer
                    .render_prompt_for_call(key, &prompt.name, &variables, Some(project_id))
                    .await?;
            }
            Ok(MangaHostReply::PromptValid)
        }
        MangaHostCall::PrepareCall(draft) => {
            if run.is_some_and(|(input, _)| {
                draft.workflow_run_id != Some(input.workflow_run_id)
                    || !draft
                        .call_key
                        .starts_with(&format!("manga_pipeline:{}:", input.chapter_id))
            }) {
                return Err(AppError::Forbidden("漫画模型请求不属于当前工作流".into()));
            }
            let call = prepare_manga_llm_call(renderer, project_id, draft).await?;
            let Some((scope, host)) = run else {
                return Ok(MangaHostReply::CallPrepared(MangaPreparedPreviewCall {
                    request: serde_json::to_value(call.request)?,
                    input_fingerprint: call.input_fingerprint,
                }));
            };
            let Some(validator) = model_decision(
                id,
                frames,
                verdicts,
                None,
                call.input_fingerprint.clone(),
                None,
            )
            .await?
            else {
                return Ok(MangaHostReply::ModelSkipped);
            };
            let output = host
                .run_model(scope, call, &validator, &|delta| {
                    let _ = send(
                        frames,
                        MangaHostFrame::Delta {
                            id,
                            delta: delta.into(),
                        },
                    );
                })
                .await?;
            Ok(MangaHostReply::ModelGenerated(output))
        }
        MangaHostCall::PromptFingerprint => {
            authorized_run(run)?;
            let value = manga_pipeline_prompt_fingerprint(renderer, project_id).await?;
            Ok(MangaHostReply::PromptFingerprint(value))
        }
        MangaHostCall::GenerateImage(job) => {
            let (input, host) = authorized_run(run)?;
            let image = &job.input;
            if image.project_id != project_id
                || image.chapter_number != input.chapter_number
                || job.plan.chapter_id != input.chapter_id
                || job.resume_from_checkpoint != input.resume_from_checkpoint
                || job
                    .bound_image_id
                    .is_some_and(|id| id <= 0 || !input.resume_from_checkpoint)
                || input
                    .page_number
                    .is_some_and(|page| i32::try_from(page).ok() != Some(image.page_number))
                || !input
                    .image_size
                    .is_some_and(|size| size.width == image.width && size.height == image.height)
            {
                return Err(AppError::Forbidden("漫画成图请求超出当前任务范围".into()));
            }
            let output = host
                .image_generator()
                .generate_page_image(
                    user_id,
                    *job,
                    input.workflow_run_id,
                    &|current, total, message| {
                        let _ = send(
                            frames,
                            MangaHostFrame::ImageProgress {
                                id,
                                current,
                                total,
                                message: message.into(),
                            },
                        );
                    },
                    host.cancel_token().clone(),
                )
                .await?;
            Ok(MangaHostReply::ImageGenerated(output))
        }
        MangaHostCall::OptimizePrompt(_) => {
            Err(AppError::Forbidden("漫画流水线收到提示词优化回调".into()))
        }
    }
}

async fn model_decision(
    id: u64,
    frames: &mpsc::UnboundedSender<MangaHostFrame>,
    mut verdicts: mpsc::UnboundedReceiver<MangaModelAction>,
    workflow_run_id: Option<i64>,
    input_fingerprint: Value,
    timeout: Option<Duration>,
) -> Result<Option<WorkerValidator<'_>>, AppError> {
    send(
        frames,
        MangaHostFrame::ModelPrepared {
            id,
            workflow_run_id,
            input_fingerprint,
        },
    )?;
    match receive_model_action(&mut verdicts, timeout).await? {
        MangaModelAction::Skip => Ok(None),
        MangaModelAction::Generate => Ok(Some(WorkerValidator {
            id,
            frames,
            verdicts: Mutex::new(verdicts),
            timeout,
        })),
        MangaModelAction::Validation(_) => Err(unexpected_model_action()),
    }
}

fn authorized_run(run: Option<RunHost<'_>>) -> Result<RunHost<'_>, AppError> {
    run.ok_or_else(|| AppError::Forbidden("漫画预检或预览请求不能执行生成".into()))
}

struct WorkerValidator<'a> {
    id: u64,
    frames: &'a mpsc::UnboundedSender<MangaHostFrame>,
    verdicts: Mutex<mpsc::UnboundedReceiver<MangaModelAction>>,
    timeout: Option<Duration>,
}

#[async_trait::async_trait]
impl MangaModelOutputValidator for WorkerValidator<'_> {
    async fn validate(&self, output: &str) -> Result<Value, AppError> {
        send(
            self.frames,
            MangaHostFrame::Validate {
                id: self.id,
                output: output.into(),
            },
        )?;
        let mut verdicts = self.verdicts.lock().await;
        let action = receive_model_action(&mut verdicts, self.timeout).await?;
        match action {
            MangaModelAction::Validation(result) => result.map_err(callback_app_error),
            _ => Err(unexpected_model_action()),
        }
    }
}

async fn receive_model_action(
    verdicts: &mut mpsc::UnboundedReceiver<MangaModelAction>,
    timeout: Option<Duration>,
) -> Result<MangaModelAction, AppError> {
    let action = if let Some(timeout) = timeout {
        tokio::time::timeout(timeout, verdicts.recv())
            .await
            .map_err(|_| AppError::Timeout("等待漫画 Worker 校验优化结果超时".into()))?
    } else {
        verdicts.recv().await
    };
    action.ok_or_else(closed)
}

fn unexpected_model_action() -> AppError {
    AppError::ConfigError("漫画 Worker 在当前阶段返回了不匹配的模型操作".into())
}

fn send(
    writer: &mpsc::UnboundedSender<MangaHostFrame>,
    frame: MangaHostFrame,
) -> Result<(), AppError> {
    writer.send(frame).map_err(|_| closed())
}

fn closed() -> AppError {
    AppError::ConfigError("漫画 Worker 已退出流水线连接".into())
}

fn stream_error(error: std::io::Error) -> AppError {
    AppError::ConfigError(format!("漫画跨进程连接失败：{error}"))
}
