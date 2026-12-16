use std::sync::Arc;

use a4n_error::AppError;
use a4n_service_protocol::{GenerationError, GenerationUsage};

use crate::generation::{events::GenerationTaskSession, generation_public_error};

use super::AgentLoopExecutionError;

impl crate::OrchestratorContext {
    pub(crate) async fn acquire_optimization_task_execution(
        &self,
        handle: &a4n_api_contract::generation_tasks::GenerationTaskHandle,
    ) -> Result<Option<crate::context::GenerationTaskExecution>, String> {
        let Some(execution) = self
            .acquire_generation_task_execution(handle)
            .await
            .map_err(|error| error.to_string())?
        else {
            return Ok(None);
        };
        let error = match self
            .generation_task_initiator_package_id(&handle.task_id, handle.attempt)
            .await
        {
            Ok(None) => return Ok(Some(execution)),
            Ok(Some(package)) => AppError::InvalidArgument(format!(
                "内容优化任务不支持功能包调用来源 {package}；请重新发起优化，已保存内容保持不变"
            )),
            Err(error) => error,
        };
        let workflow_run_id = execution.session.snapshot().started.workflow_run_id;
        let generation_message = error.to_string();
        let generation_error = app_error_to_generation_error(error, "optimization_source");
        let workflow_error = if let Some(workflow_run_id) = workflow_run_id {
            self.fail_workflow_run_validated(workflow_run_id, &generation_message)
                .await
                .err()
                .map(|error| (workflow_run_id, error))
        } else {
            None
        };
        let mut message = execution.fail(generation_error).await;
        if let Some((workflow_run_id, workflow_error)) = workflow_error {
            message.push_str(&format!(
                "; generation workflow {workflow_run_id} 终态写入失败: {workflow_error}"
            ));
        }
        Err(message)
    }
}

pub(in crate::optimize) use crate::generation::generation_progress as optimize_progress;

pub(in crate::optimize) struct GenerationStreamCompletion {
    pub(in crate::optimize) raw_utf8_bytes: u64,
    pub(in crate::optimize) raw_sha256: String,
    pub(in crate::optimize) final_usage: Option<GenerationUsage>,
}

pub(in crate::optimize) fn agent_loop_error_to_generation_error(
    error: AgentLoopExecutionError,
) -> GenerationError {
    match error {
        AgentLoopExecutionError::Generation(error) => error,
        AgentLoopExecutionError::App(error) => app_error_to_generation_error(error, "agent_loop"),
    }
}

pub(in crate::optimize) fn app_error_to_generation_error(
    error: AppError,
    stage_code: &str,
) -> GenerationError {
    let (code, stage) = match error {
        AppError::Cancelled => ("generation_interrupted", "provider_stream"),
        AppError::LlmError(_) | AppError::Timeout(_) => ("provider_job_failed", "provider_stream"),
        AppError::Database(_) | AppError::Serialization(_) => {
            ("generation_persist_failed", "persist")
        }
        AppError::Forbidden(_) | AppError::Unauthorized(_) | AppError::NotFound(_) => {
            ("generation_task_forbidden", stage_code)
        }
        AppError::InvalidArgument(_) | AppError::InvalidState { .. } => {
            ("generation_request_invalid", stage_code)
        }
        _ => ("generation_persist_failed", stage_code),
    };
    generation_public_error(code, stage, error)
}

pub(in crate::optimize) fn generation_stream_completion(
    session: &Arc<GenerationTaskSession>,
) -> Result<GenerationStreamCompletion, GenerationError> {
    let stream = session
        .snapshot()
        .streams
        .into_iter()
        .find(|stream| stream.stream_id == "raw_json")
        .ok_or_else(|| {
            generation_public_error(
                "generation_checkpoint_unavailable",
                "checkpoint",
                "Optimize generation 缺少 raw_json generation stream",
            )
        })?;
    let raw_utf8_bytes = u64::try_from(stream.text.len()).map_err(|_| {
        generation_public_error(
            "generation_event_invalid",
            "checkpoint",
            "Optimize raw_json 长度超出 generation 协议范围",
        )
    })?;
    Ok(GenerationStreamCompletion {
        raw_utf8_bytes,
        raw_sha256: stream.sha256,
        final_usage: session.snapshot().usage,
    })
}
