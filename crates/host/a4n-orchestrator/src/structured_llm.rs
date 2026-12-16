use a4n_error::AppError;
use a4n_llm_provider_contract::provider::ChatRequest;
use serde::de::DeserializeOwned;
use tokio_util::sync::CancellationToken;

use crate::source_markers::SourceMarkerMap;

mod custom_output;
mod recovery;
pub(crate) const UNVALIDATED_OUTPUT_ARTIFACT: &str = "shooting_script_raw_response_only_v1";
pub(crate) use custom_output::{attach_model_output_artifacts, prepare_custom_output_checkpoint};
pub(crate) use recovery::{
    correct_llm_response, correct_llm_response_using, is_output_error, structured_chat_response,
};

#[derive(Debug, Clone, Copy)]
pub(crate) struct StructuredLlmProgress {
    pub(crate) spec: a4n_progress::StructuredJsonProgressSpec,
    pub(crate) span: a4n_progress::ProgressSpan,
}

#[derive(Debug, Clone)]
pub(crate) struct StructuredLlmStreamResult {
    pub(crate) response_content: String,
    pub(crate) usage: Option<a4n_llm_provider_contract::provider::UsageInfo>,
    pub(crate) finish_reason: Option<String>,
}

pub(crate) struct ChatJsonStreamInput<'a> {
    pub(crate) request: ChatRequest,
    pub(crate) prompt_name: &'a str,
    pub(crate) truncated_message: &'a str,
    pub(crate) structured_progress: Option<StructuredLlmProgress>,
    pub(crate) cancel_token: Option<&'a CancellationToken>,
}

pub(crate) use a4n_domain::llm::parse_strict_json_response;

pub(crate) fn parse_source_marked_json_response<T>(
    raw: &str,
    context: &str,
    markers: &SourceMarkerMap,
) -> Result<T, AppError>
where
    T: DeserializeOwned,
{
    let value: serde_json::Value = parse_strict_json_response(raw, context)?;
    let value = markers.decode_output(&value)?;
    serde_json::from_value(value).map_err(AppError::Serialization)
}

pub(crate) use a4n_workflow_core::ensure_checkpoint_parsed_output_matches;

pub(crate) async fn restored_llm_stage_output<T, F, Validation>(
    checkpoint_parsed_output: &serde_json::Value,
    response_content: &str,
    checkpoint_key: &str,
    prompt_name: &str,
    validate: F,
) -> Result<(serde_json::Value, T), AppError>
where
    T: serde::Serialize,
    F: FnOnce(serde_json::Value) -> Validation,
    Validation: std::future::Future<Output = Result<T, AppError>>,
{
    let reparsed = validate(parse_strict_json_response(response_content, prompt_name)?).await?;
    let parsed_json = serde_json::to_value(&reparsed)?;
    ensure_checkpoint_parsed_output_matches(
        checkpoint_parsed_output,
        &parsed_json,
        checkpoint_key,
    )?;
    Ok((parsed_json, reparsed))
}

pub(crate) fn llm_response_preview(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "<empty>".to_string();
    }
    let prefix = trimmed.chars().take(180).collect::<String>();
    if trimmed.chars().count() <= 260 {
        return prefix;
    }
    let suffix = trimmed
        .chars()
        .rev()
        .take(80)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<String>();
    format!("{prefix} … {suffix}")
}
