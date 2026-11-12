use std::sync::Mutex;

use crate::structured_llm::StructuredLlmProgress;
use a4n_error::AppError;
use a4n_llm_provider_contract::provider::LlmProvider;
use a4n_progress::{ProgressPhaseKind, StructuredJsonProgressTracker};
use a4n_service_protocol::{GenerationError, ProgressEvent, UsageEvent};
use async_trait::async_trait;

use super::events::{GenerationEventPublisher, GenerationSessionError};
use super::stream::{LlmGenerationOutput, LlmGenerationRequest, execute_llm_generation};
use super::{generation_progress, generation_public_error};

struct StructuredStreamState<'a> {
    report: &'a mut (dyn FnMut(ProgressEvent) -> Result<(), AppError> + Send),
    delta: Option<&'a mut (dyn FnMut(&str) -> Result<(), AppError> + Send)>,
    tracker: Option<StructuredJsonProgressTracker>,
    current: u32,
}

struct StructuredStreamPublisher<'a> {
    state: Mutex<StructuredStreamState<'a>>,
    observer: Option<&'a dyn GenerationEventPublisher>,
}

#[async_trait]
impl GenerationEventPublisher for StructuredStreamPublisher<'_> {
    async fn progress(&self, mut event: ProgressEvent) -> Result<(), GenerationSessionError> {
        {
            let mut state = self.state.lock().expect("structured stream mutex poisoned");
            if let Some(current) = event.current {
                state.current = state.current.max(u32::try_from(current).map_err(|_| {
                    GenerationSessionError::Contract("结构化进度超出 u32 范围".into())
                })?);
            }
            event.current = Some(state.current.into());
            (state.report)(event.clone()).map_err(GenerationSessionError::from)?;
        }
        if let Some(observer) = self.observer {
            // The business callback owns task-wide counters; a field span is local to this call.
            event.current = None;
            event.total = None;
            observer.progress(event).await?;
        }
        Ok(())
    }

    async fn text_delta(&self, stream_id: &str, delta: &str) -> Result<(), GenerationSessionError> {
        if stream_id != "main" {
            if let Some(observer) = self.observer {
                observer.text_delta(stream_id, delta).await?;
            }
            return Ok(());
        }
        let (forward, milestones) = {
            let mut state = self.state.lock().expect("structured stream mutex poisoned");
            let forward = state.delta.is_none();
            if let Some(sink) = state.delta.as_deref_mut() {
                sink(delta).map_err(GenerationSessionError::from)?;
            }
            let milestones = state
                .tracker
                .as_mut()
                .map(|tracker| tracker.consume(delta))
                .unwrap_or_default();
            (forward, milestones)
        };
        if forward && let Some(observer) = self.observer {
            observer.text_delta(stream_id, delta).await?;
        }
        for milestone in milestones {
            let mut event = generation_progress(
                "provider_structure",
                ProgressPhaseKind::StructuredOutput,
                &milestone.message,
            );
            event.current = Some(milestone.current.into());
            event.total = Some(milestone.total.into());
            self.progress(event).await?;
        }
        Ok(())
    }

    async fn usage(&self, _event: UsageEvent) -> Result<(), GenerationSessionError> {
        Ok(())
    }
}

pub(crate) async fn execute_structured_llm_generation<'a>(
    llm: &dyn LlmProvider,
    input: LlmGenerationRequest<'_>,
    structured: Option<StructuredLlmProgress>,
    report: &'a mut (dyn FnMut(ProgressEvent) -> Result<(), AppError> + Send),
    delta: Option<&'a mut (dyn FnMut(&str) -> Result<(), AppError> + Send)>,
    observer: Option<&'a dyn GenerationEventPublisher>,
) -> Result<LlmGenerationOutput, GenerationError> {
    let publisher = StructuredStreamPublisher {
        state: Mutex::new(StructuredStreamState {
            report,
            delta,
            current: structured
                .map(|progress| progress.span.start())
                .unwrap_or(0),
            tracker: structured
                .map(|progress| StructuredJsonProgressTracker::new(progress.spec, progress.span)),
        }),
        observer,
    };
    let output = execute_llm_generation(llm, &publisher, input).await?;
    if let Some(structured) = structured {
        let mut event = generation_progress(
            "model_output_parse",
            ProgressPhaseKind::Parse,
            "输出完成，正在解析结构化结果",
        );
        event.current = Some(structured.span.end().into());
        publisher
            .progress(event)
            .await
            .map_err(|error| generation_public_error(error.code(), "structured_progress", error))?;
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use a4n_llm_provider_contract::provider::ChatRequest;
    use a4n_progress::{FieldMilestone, ProgressSpan, StructuredJsonProgressSpec};

    fn request() -> LlmGenerationRequest<'static> {
        LlmGenerationRequest {
            request: ChatRequest::system_user("JSON", "items", None, Some(100)),
            stream_id: "main".into(),
            cancellation: Default::default(),
            checkpoint: None,
            usage_base: None,
        }
    }

    #[tokio::test]
    async fn structured_fields_share_the_stream_driver_and_preserve_text() {
        const FIELDS: &[FieldMilestone] = &[FieldMilestone::new("name", "名称", 1)];
        let raw = r#"{"items":[{"name":"一"},{"name":"二"}]}"#;
        let provider = a4n_test_support::llm::SequenceLlmProvider::new(vec![raw]);
        let mut events = Vec::new();
        let mut chunks = String::new();
        let mut report = |event| {
            events.push(event);
            Ok(())
        };
        let mut delta = |text: &str| {
            chunks.push_str(text);
            Ok(())
        };
        let output = execute_structured_llm_generation(
            &provider,
            request(),
            Some(StructuredLlmProgress {
                spec: StructuredJsonProgressSpec {
                    root_array_key: "items",
                    item_label: "条目",
                    expected_items: Some(2),
                    milestones: FIELDS,
                },
                span: ProgressSpan::new(20, 80),
            }),
            &mut report,
            Some(&mut delta),
            None,
        )
        .await
        .unwrap();
        assert_eq!(output.content, raw);
        assert_eq!(chunks, raw);
        assert!(
            events
                .iter()
                .any(|event| event.phase_kind == ProgressPhaseKind::ModelConnect)
        );
        assert!(
            events
                .iter()
                .any(|event| event.phase_kind == ProgressPhaseKind::StructuredOutput)
        );
        assert!(
            events
                .windows(2)
                .all(|pair| pair[0].current <= pair[1].current)
        );
        assert_eq!(events.last().unwrap().current, Some(80));
        assert_eq!(events.last().unwrap().phase_kind, ProgressPhaseKind::Parse);
    }

    #[tokio::test]
    async fn cancellation_during_final_parse_keeps_the_cancellation_code() {
        let provider = a4n_test_support::llm::SequenceLlmProvider::new(vec![r#"{"items":[]}"#]);
        let mut report = |event: ProgressEvent| {
            if event.phase_kind == ProgressPhaseKind::Parse {
                return Err(AppError::Cancelled);
            }
            Ok(())
        };
        let error = execute_structured_llm_generation(
            &provider,
            request(),
            Some(StructuredLlmProgress {
                spec: StructuredJsonProgressSpec {
                    root_array_key: "items",
                    item_label: "条目",
                    expected_items: Some(0),
                    milestones: &[],
                },
                span: ProgressSpan::new(20, 80),
            }),
            &mut report,
            None,
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(error.code.as_str(), "generation_interrupted");
    }

    #[tokio::test]
    async fn progress_failures_keep_their_cause() {
        let provider = a4n_test_support::llm::SequenceLlmProvider::new(vec!["{}"]);
        let mut report = |_| Err(AppError::LlmError("progress sink closed".into()));
        let error =
            execute_structured_llm_generation(&provider, request(), None, &mut report, None, None)
                .await
                .unwrap_err();
        assert!(error.message.contains("progress sink closed"));
    }
}
