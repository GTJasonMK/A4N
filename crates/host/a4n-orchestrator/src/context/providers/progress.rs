use std::sync::Arc;

use a4n_domain::workflow::WorkflowRunSummary;
use a4n_error::AppError;
use a4n_llm_provider_contract::provider::ChatRequest;
use a4n_progress::ProgressMeta;
use a4n_service_protocol::{ProgressEvent, UsageEvent};
use a4n_task_runtime::channel::TaskHandle;
use async_trait::async_trait;

use crate::OrchestratorContext;
use crate::generation::checkpoint::{GenerationCheckpointMetadata, GenerationCheckpointWriter};
use crate::generation::events::{
    GenerationEventPublisher, GenerationSessionError, GenerationTaskSession,
    SessionGenerationEventPublisher,
};
use crate::workflow::WorkflowProgressPhaseInput;

/// Both task transports consume the same model lifecycle; business counters stay authoritative.
pub(super) struct ModelProgressPublisher<'a> {
    service: &'a OrchestratorContext,
    run: Option<WorkflowRunSummary>,
    generation: Option<(SessionGenerationEventPublisher, Arc<GenerationTaskSession>)>,
    task: Option<Arc<TaskHandle>>,
    stream_reporter: Option<&'a (dyn Fn(&str) + Send + Sync)>,
    stream_id: String,
    correcting: bool,
}

impl<'a> ModelProgressPublisher<'a> {
    pub(super) async fn new(
        service: &'a OrchestratorContext,
        request: &ChatRequest,
        stream_reporter: Option<&'a (dyn Fn(&str) + Send + Sync)>,
        correcting: bool,
    ) -> Result<Self, AppError> {
        let trace = request.trace_context.as_ref();
        let run = match trace.and_then(|trace| trace.workflow_run_id) {
            Some(id) => Some(service.workflow_run_summary(id).await?),
            None => None,
        };
        if run.as_ref().is_some_and(|run| run.status == "cancelled") {
            return Err(AppError::Cancelled);
        }
        let task_id = run.as_ref().and_then(|run| run.active_task_id.as_deref());
        let generation = task_id.and_then(|id| service.generation.model_progress_session(id));
        let task = task_id.and_then(|id| service.task_manager.get(id));
        let call_key = trace
            .map(|trace| trace.call_key.as_deref().unwrap_or(&trace.step_key))
            .unwrap_or("model");
        let hash = a4n_domain::source_text_hash(call_key);
        Ok(Self {
            service,
            run,
            generation,
            task,
            stream_reporter,
            stream_id: if correcting {
                format!("correction_{}", &hash[..16])
            } else {
                format!("preview_{}", &hash[..16])
            },
            correcting,
        })
    }

    pub(super) fn task_cancellation(&self) -> Option<tokio_util::sync::CancellationToken> {
        self.task.as_ref().map(|task| task.cancel_token.clone())
    }

    fn error(error: impl ToString) -> GenerationSessionError {
        GenerationSessionError::InvalidSession(error.to_string())
    }
}

#[async_trait]
impl GenerationEventPublisher for ModelProgressPublisher<'_> {
    async fn progress(&self, mut event: ProgressEvent) -> Result<(), GenerationSessionError> {
        if self.correcting {
            event.stage_code = "model_output_correction".into();
            event.message = format!("正在纠正模型输出：{}", event.message);
        }
        if let Some((publisher, session)) = &self.generation {
            publisher.progress(event).await?;
            GenerationCheckpointWriter::new(self.service.database.clone())
                .persist_if_due(session, GenerationCheckpointMetadata::default(), false)
                .await
                .map_err(Self::error)?;
            return Ok(());
        }
        let Some(run) = &self.run else {
            return Ok(());
        };
        let meta = ProgressMeta::new(
            &run.workflow_kind,
            &event.stage_code,
            &event.message,
            event.phase_kind,
        )
        .with_detail(&event.message);
        self.service
            .record_workflow_progress_phase(WorkflowProgressPhaseInput {
                workflow_run_id: run.id,
                task_id: run.active_task_id.as_deref(),
                message: &event.message,
                meta: Some(meta.clone()),
            })
            .await
            .map_err(GenerationSessionError::from)?;
        if let Some(task) = &self.task {
            task.update_progress_phase(&event.message, Some(meta));
        }
        Ok(())
    }

    async fn text_delta(&self, stream_id: &str, delta: &str) -> Result<(), GenerationSessionError> {
        if stream_id != "main" && stream_id != crate::generation::stream::REASONING_STREAM_ID {
            return Ok(());
        }
        if stream_id == "main"
            && let Some(reporter) = self.stream_reporter
        {
            reporter(delta);
        } else if let Some((publisher, _)) = &self.generation {
            let id = if stream_id == "main" {
                self.stream_id.clone()
            } else {
                format!("{}_reasoning", self.stream_id)
            };
            publisher.text_delta(&id, delta).await?;
        } else if let Some(task) = &self.task {
            task.append_stream_text(delta);
        }
        Ok(())
    }

    async fn usage(&self, _event: UsageEvent) -> Result<(), GenerationSessionError> {
        // Per-call accounting belongs to the provider; only the task owner aggregates usage.
        Ok(())
    }
}

#[cfg(test)]
mod tests;
