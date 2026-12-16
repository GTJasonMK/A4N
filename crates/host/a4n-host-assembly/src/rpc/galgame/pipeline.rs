use std::{collections::HashSet, io, time::Duration};

use a4n_api_contract::galgame::GalgamePipelineStopAfter;
use a4n_domain::galgame::GalgamePipelineStartStage as Stage;
use a4n_error::AppError;
use a4n_galgame_host_contract::{
    pipeline::{
        GALGAME_PIPELINE_RUN_OPERATION, GalgameModelOutputValidator, GalgameModelStage,
        GalgamePipelineHostFrame, GalgamePipelineHostPort, GalgamePipelineRunRequest,
        GalgamePipelineWorkerFrame, GalgameSourceSyncHostPort, GalgameTextRunRequest,
        GalgameTextRunResult,
    },
    records::GALGAME_RECORD_WORKER_ID,
};
use a4n_worker_client::{
    user_principal_with_scope, validate_command_response, worker_response_payload,
};
use a4n_worker_runtime::worker_frames;
use bytes::{Bytes, BytesMut};
use futures::{Sink, SinkExt, Stream, StreamExt};
use serde_json::Value;
use tokio::sync::Mutex;

use super::GalgameRpcClient;
use crate::rpc::map_worker_response_error_for_worker;

#[derive(Clone, Copy)]
pub(super) enum TextHost<'a> {
    Pipeline(&'a dyn GalgamePipelineHostPort),
    SourceSync(&'a dyn GalgameSourceSyncHostPort),
}

pub(super) async fn run(
    rpc: &GalgameRpcClient,
    user_id: i64,
    input: GalgameTextRunRequest,
    host: TextHost<'_>,
) -> Result<GalgameTextRunResult, AppError> {
    let project_id = Some(input.project_id());
    let operation = GALGAME_PIPELINE_RUN_OPERATION;
    let principal = user_principal_with_scope(user_id, project_id, "无效的 Galgame 用户或项目")?;
    let (transport, envelope) = rpc
        .0
        .resolve_command(principal, project_id, operation, false)?;
    let socket = transport
        .encode_command(operation, envelope.clone(), &input)
        .map_err(|error| rpc.0.command_error(error))?
        .open_stream()
        .await
        .map_err(|error| rpc.0.command_error(error))?;
    let stream = Mutex::new(worker_frames(socket));
    let timeout = transport.request_timeout();
    let validator = WorkerValidator {
        stream: &stream,
        timeout,
    };
    let mut scope = match &input {
        GalgameTextRunRequest::Pipeline(input) => Some(CallbackScope::new(input)),
        GalgameTextRunRequest::RegenerateScene(_) => None,
    };
    let mut projection = None;
    let mut adapted = HashSet::new();
    let mut source_sync = SourceSyncCallbacks::default();
    loop {
        let frame = receive(&mut *stream.lock().await, timeout).await?;
        match frame {
            GalgamePipelineWorkerFrame::AdaptChapter(chapter_id) => {
                let TextHost::Pipeline(host) = host else {
                    return Err(out_of_scope());
                };
                let scope = scope.as_ref().ok_or_else(out_of_scope)?;
                if scope.assets_only
                    || projection.is_some()
                    || chapter_id <= 0
                    || !adapted.insert(chapter_id)
                {
                    return Err(out_of_scope());
                }
                host.ensure_adaptation(chapter_id).await?;
            }
            GalgamePipelineWorkerFrame::AdaptSyncedChapter {
                chapter_id,
                previous_plan_id,
            } => {
                let TextHost::SourceSync(host) = host else {
                    return Err(out_of_scope());
                };
                source_sync.begin_adaptation(chapter_id, previous_plan_id)?;
                host.prepare_adaptation(chapter_id, previous_plan_id)
                    .await?;
            }
            GalgamePipelineWorkerFrame::Progress { stage, message } => {
                let TextHost::Pipeline(host) = host else {
                    return Err(out_of_scope());
                };
                let scope = scope.as_ref().ok_or_else(out_of_scope)?;
                if stage.order() > scope.last_stage.order()
                    || (scope.assets_only && stage != Stage::AssetGeneration)
                {
                    return Err(out_of_scope());
                }
                host.report_progress(stage, &message).await?;
            }
            GalgamePipelineWorkerFrame::ModelContext(value) => {
                let scope = scope.as_ref().ok_or_else(out_of_scope)?;
                if scope.assets_only || !value.is_object() || projection.replace(value).is_some() {
                    return Err(out_of_scope());
                }
            }
            GalgamePipelineWorkerFrame::ModelStage(request) => match host {
                TextHost::Pipeline(host) => {
                    scope
                        .as_mut()
                        .ok_or_else(out_of_scope)?
                        .begin_model(request.stage.info().stage)?;
                    let projection = projection.as_ref().ok_or_else(out_of_scope)?;
                    host.run_model_stage(request, projection, &validator)
                        .await?;
                }
                TextHost::SourceSync(host) => {
                    if request.fingerprint_user_prompt.is_some() {
                        return Err(out_of_scope());
                    }
                    source_sync.begin_model(request.stage)?;
                    host.run_model_stage(request, &validator).await?;
                }
            },
            GalgamePipelineWorkerFrame::Validation(_) => return Err(out_of_scope()),
            GalgamePipelineWorkerFrame::Completed(response) => {
                validate_command_response(&envelope.request_id, &envelope.trace_id, &response)
                    .map_err(|error| AppError::ConfigError(error.to_string()))?;
                if response.operation.operation_id != operation {
                    return Err(AppError::ConfigError(
                        "Galgame Worker 返回了其他操作的结果".into(),
                    ));
                }
                let result = worker_response_payload(
                    response,
                    GALGAME_RECORD_WORKER_ID,
                    Some(operation),
                    |error| {
                        map_worker_response_error_for_worker(
                            error,
                            GALGAME_RECORD_WORKER_ID,
                            operation,
                        )
                    },
                )?;
                if matches!(host, TextHost::SourceSync(_)) && !source_sync.completed() {
                    return Err(out_of_scope());
                }
                return Ok(result);
            }
        }
        send(
            &mut *stream.lock().await,
            GalgamePipelineHostFrame::Acknowledged,
        )
        .await?;
    }
}

const SOURCE_SYNC_STAGES: [GalgameModelStage; 3] = [
    GalgameModelStage::ScriptAdaptation,
    GalgameModelStage::CharacterStaging,
    GalgameModelStage::VisualPlanning,
];

#[derive(Default)]
struct SourceSyncCallbacks {
    adaptation_started: bool,
    model_count: usize,
}

impl SourceSyncCallbacks {
    fn begin_adaptation(&mut self, chapter_id: i64, previous_plan_id: i64) -> Result<(), AppError> {
        if self.adaptation_started || chapter_id <= 0 || previous_plan_id <= 0 {
            return Err(out_of_scope());
        }
        self.adaptation_started = true;
        Ok(())
    }

    fn begin_model(&mut self, stage: GalgameModelStage) -> Result<(), AppError> {
        if !self.adaptation_started || SOURCE_SYNC_STAGES.get(self.model_count) != Some(&stage) {
            return Err(out_of_scope());
        }
        self.model_count += 1;
        Ok(())
    }

    fn completed(&self) -> bool {
        self.model_count == SOURCE_SYNC_STAGES.len()
    }
}

struct CallbackScope {
    assets_only: bool,
    last_stage: Stage,
    last_model_order: i32,
}

impl CallbackScope {
    fn new(input: &GalgamePipelineRunRequest) -> Self {
        Self {
            assets_only: input.input.start_from_stage == Some(Stage::AssetGeneration),
            last_stage: match input.input.stop_after {
                Some(GalgamePipelineStopAfter::BranchDesign) => Stage::BranchDesign,
                Some(GalgamePipelineStopAfter::Script) => Stage::PersistScript,
                None => Stage::AssetGeneration,
            },
            last_model_order: 0,
        }
    }

    fn begin_model(&mut self, stage: Stage) -> Result<(), AppError> {
        let order = stage.order();
        if self.assets_only || order <= self.last_model_order || order > self.last_stage.order() {
            return Err(out_of_scope());
        }
        self.last_model_order = order;
        Ok(())
    }
}

struct WorkerValidator<'a, S> {
    stream: &'a Mutex<S>,
    timeout: Duration,
}

#[async_trait::async_trait]
impl<S> GalgameModelOutputValidator for WorkerValidator<'_, S>
where
    S: Stream<Item = io::Result<BytesMut>> + Sink<Bytes, Error = io::Error> + Unpin + Send,
{
    async fn validate(&self, value: Value) -> Result<Value, AppError> {
        let mut stream = self.stream.lock().await;
        send(&mut *stream, GalgamePipelineHostFrame::Validate(value)).await?;
        match receive(&mut *stream, self.timeout).await? {
            GalgamePipelineWorkerFrame::Validation(result) => result.map_err(|error| {
                map_worker_response_error_for_worker(
                    &error,
                    GALGAME_RECORD_WORKER_ID,
                    GALGAME_PIPELINE_RUN_OPERATION,
                )
            }),
            _ => Err(out_of_scope()),
        }
    }
}

async fn send(
    stream: &mut (impl Sink<Bytes, Error = io::Error> + Unpin),
    frame: GalgamePipelineHostFrame,
) -> Result<(), AppError> {
    stream.send(serde_json::to_vec(&frame)?.into()).await?;
    Ok(())
}

async fn receive(
    stream: &mut (impl Stream<Item = io::Result<BytesMut>> + Unpin),
    timeout: Duration,
) -> Result<GalgamePipelineWorkerFrame, AppError> {
    let frame = tokio::time::timeout(timeout, stream.next())
        .await
        .map_err(|_| AppError::Timeout("等待 Galgame 文本 Worker 超时".into()))?
        .ok_or_else(|| AppError::ConfigError("Galgame 文本 Worker 已断开".into()))??;
    Ok(serde_json::from_slice(&frame)?)
}

fn out_of_scope() -> AppError {
    AppError::Forbidden("Galgame 文本回调超出当前阶段或运行范围".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branch_review_allows_one_branch_model_callback() {
        let mut scope = CallbackScope {
            assets_only: false,
            last_stage: Stage::BranchDesign,
            last_model_order: 0,
        };
        assert!(scope.begin_model(Stage::BranchDesign).is_ok());
        assert!(scope.begin_model(Stage::BranchDesign).is_err());
        assert!(scope.begin_model(Stage::ScriptAdaptation).is_err());
        scope.assets_only = true;
        scope.last_stage = Stage::AssetGeneration;
        assert!(scope.begin_model(Stage::ScriptAdaptation).is_err());
    }

    #[test]
    fn source_sync_allows_one_adaptation_and_three_ordered_stages() {
        let mut scope = SourceSyncCallbacks::default();
        assert!(
            scope
                .begin_model(GalgameModelStage::ScriptAdaptation)
                .is_err()
        );
        assert!(scope.begin_adaptation(1, 2).is_ok());
        assert!(scope.begin_adaptation(1, 2).is_err());
        assert!(scope.begin_model(GalgameModelStage::BranchDesign).is_err());
        for stage in SOURCE_SYNC_STAGES {
            assert!(scope.begin_model(stage).is_ok());
            assert!(scope.begin_model(stage).is_err());
        }
        assert!(scope.completed());
    }
}
