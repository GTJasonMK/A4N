use std::future::Future;

use a4n_error::AppError;
use a4n_llm_provider_contract::ChatRequest;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::OrchestratorContext;
use a4n_prompt::rendering::PromptRenderer;

mod execution;
mod preparation;
mod restoration;

use execution::execute_workflow_llm_once;
use preparation::prepare_workflow_llm_once;
use restoration::restore_workflow_llm_once;

pub(crate) const WORKFLOW_LLM_TEMPERATURE: f32 = 0.25;

pub(crate) fn workflow_json_request(
    system: a4n_domain::prompt::PromptDefinition,
    user: String,
    prompt_name: &str,
) -> Result<a4n_llm_provider_contract::provider::ChatRequest, AppError> {
    use a4n_llm_provider_contract::provider::ChatRequest;
    let schema = if prompt_name == "chapter_media_adaptation_plan" {
        a4n_domain::json_contract::typed_output_schema::<
            a4n_domain::media_authoring::AdaptationPlanV1,
        >()
    } else {
        crate::galgame::galgame_output_schema(prompt_name)?
    };
    ChatRequest::from_prompt_definition(
        system,
        user,
        Vec::new(),
        Some(WORKFLOW_LLM_TEMPERATURE),
        None,
    )?
    .with_json_schema_response_format(prompt_name, schema, false)
}

pub(crate) struct WorkflowLlmOnceInput<'a> {
    pub prompt_renderer: &'a dyn PromptRenderer,
    pub project_id: i64,
    pub root_project_id: i64,
    pub workflow_run_id: i64,
    pub workflow: &'a str,
    pub step_key: String,
    pub stage_key: &'a str,
    pub call_order: i32,
    pub prompt_name: &'a str,
    pub prompt_assembly_call_key: &'a str,
    pub user_prompt: String,
    pub cancel_token: Option<&'a CancellationToken>,
}

struct PreparedWorkflowLlmOnce {
    request: ChatRequest,
    fingerprint_json: Value,
    input_fingerprint_sha256: String,
}

impl OrchestratorContext {
    pub(crate) async fn run_workflow_llm_once<T, F, Validation>(
        &self,
        input: WorkflowLlmOnceInput<'_>,
        stream_reporter: Option<&(dyn Fn(&str) + Send + Sync)>,
        validate: F,
    ) -> Result<(Value, T), AppError>
    where
        T: serde::Serialize + Send,
        F: Fn(Value) -> Validation + Sync,
        Validation: Future<Output = Result<T, AppError>> + Send,
    {
        if self
            .workflow_run_status_record_by_id(input.workflow_run_id)
            .await?
            .status
            == super::WORKFLOW_STATUS_CANCELLED
        {
            return Err(AppError::Cancelled);
        }
        if input
            .cancel_token
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(AppError::Cancelled);
        }
        let prepared = prepare_workflow_llm_once(&input).await?;
        self.mark_workflow_current_step(input.workflow_run_id, input.stage_key)
            .await?;
        if let Some(restored) =
            restore_workflow_llm_once(self, &input, &prepared, &validate).await?
        {
            return Ok(restored);
        }
        execute_workflow_llm_once(self, &input, prepared, stream_reporter, validate).await
    }
}
