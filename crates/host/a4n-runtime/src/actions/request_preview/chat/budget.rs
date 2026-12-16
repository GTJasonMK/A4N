use super::super::contracts::{
    ChatRequestStepInput, ChatRequestStepWithBudgetInput, ModelRequestPreviewStep,
};
use super::chat_request_step_with_budget;
use crate::{AppState, dynamic_llm};
use a4n_provider_contract::LlmProviderConfig;

pub(crate) async fn chat_request_step_for_state(
    state: &AppState,
    step: ChatRequestStepInput,
) -> Result<ModelRequestPreviewStep, String> {
    let model = resolve_preview_llm_model_for_state(state).await?;
    let budget = dynamic_llm::resolve_effective_llm_preview_budget_for_config(model, &step.request)
        .map_err(|err| err.to_string())?;
    chat_request_step_with_budget(ChatRequestStepWithBudgetInput {
        step,
        model_context_tokens: budget.max_context_tokens,
        output_token_reserve: budget.output_token_reserve,
        budget_note: Some(format!(
            "预览模型={}；上下文={}；输出上限={}；输出保留={}（{}）",
            budget.model_name,
            budget.max_context_tokens,
            budget.max_output_tokens,
            budget.output_token_reserve,
            budget.output_token_source
        )),
    })
}

async fn resolve_preview_llm_model_for_state(
    state: &AppState,
) -> Result<LlmProviderConfig, String> {
    state
        .provider_runtime()
        .resolve_llm_config(None)
        .await
        .map_err(|err| err.to_string())
}
