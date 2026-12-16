use a4n_api_contract::manga::MangaGenerationEvent;
use a4n_db::workflow;
use a4n_domain::llm::parse_strict_json_response;
use a4n_error::AppError;
use a4n_manga_record_worker_contract::MangaPreviewCallRequest;
use a4n_workflow_core::ensure_checkpoint_parsed_output_matches;
use serde_json::Value;

use crate::{WorkerState, pipeline_session::MangaHost};

use super::super::contracts::MangaPromptGenerationTrace;
use super::checkpoint::load_manga_restored_llm_checkpoint;

pub(in crate::manga) struct MangaRenderTraceInput<'a> {
    pub host: &'a MangaHost,
    pub prompt_name: &'a str,
    pub workflow_run_id: i64,
    pub call_key: String,
    pub call_order: i32,
    pub restore_from_checkpoint: bool,
    pub user_content: a4n_llm_context::LlmContextManifest,
    pub temperature: f32,
    pub stream_id: String,
    pub on_delta: Option<&'a (dyn Fn(&str) + Send + Sync)>,
}

impl WorkerState {
    pub(in crate::manga) async fn render_and_validate_manga_call<T: serde::Serialize>(
        &self,
        input: MangaRenderTraceInput<'_>,
        mut validate: impl FnMut(&Value) -> Result<T, AppError>,
    ) -> Result<(MangaPromptGenerationTrace, T), AppError> {
        let MangaRenderTraceInput {
            host,
            prompt_name,
            workflow_run_id,
            call_key,
            call_order,
            restore_from_checkpoint,
            user_content,
            temperature,
            stream_id,
            on_delta,
        } = input;
        let (input_fingerprint, model) = host
            .prepare_model(MangaPreviewCallRequest {
                prompt_name: prompt_name.into(),
                workflow_run_id: Some(workflow_run_id),
                call_key: call_key.clone(),
                call_order,
                user_content,
                temperature,
            })
            .await?;
        let mut parse = |raw: &str| {
            let value = parse_strict_json_response::<Value>(raw, prompt_name)?;
            let output = validate(&value)?;
            let parsed_output = serde_json::to_value(&output)?;
            Ok((output, parsed_output))
        };
        let restored = if restore_from_checkpoint {
            load_manga_restored_llm_checkpoint(
                &self.database,
                workflow_run_id,
                &call_key,
                &input_fingerprint,
            )
            .await
        } else {
            Ok(None)
        };
        let mut validated = None;
        let response = model
            .complete(
                matches!(&restored, Ok(None)) && !host.cancellation().is_cancelled(),
                |raw| {
                    let (output, parsed) = parse(raw)?;
                    validated = Some(output);
                    Ok(parsed)
                },
                |delta| {
                    if host.cancellation().is_cancelled() {
                        return;
                    }
                    host.event(MangaGenerationEvent::Text {
                        stream_id: stream_id.clone(),
                        delta: delta.into(),
                    });
                    if let Some(report) = on_delta {
                        report(delta);
                    }
                },
            )
            .await;
        let restored = restored?;
        let response = response?;
        let restored_from_checkpoint = restored.is_some();
        let (output, response_text, usage) = if let Some(saved) = restored {
            let validated = parse(&saved.response_text).and_then(|(output, parsed)| {
                ensure_checkpoint_parsed_output_matches(
                    &saved.parsed_output,
                    &parsed,
                    &format!("漫画管线 {call_key}"),
                )?;
                Ok(output)
            });
            let output = workflow::validate_llm_call_output(
                self.database.executor(),
                workflow_run_id,
                &call_key,
                &input_fingerprint,
                validated,
            )
            .await?;
            (output, saved.response_text, saved.usage)
        } else {
            let response = response.ok_or(AppError::Cancelled)?;
            let output = validated
                .ok_or_else(|| AppError::ConfigError("漫画 Host 未校验模型结果".into()))?;
            (output, response.response_text, response.usage)
        };
        Ok((
            MangaPromptGenerationTrace {
                restored_from_checkpoint,
                prompt_name: prompt_name.into(),
                response_text,
                workflow_run_id,
                call_key,
                input_fingerprint_json: input_fingerprint,
                usage,
            },
            output,
        ))
    }
}
