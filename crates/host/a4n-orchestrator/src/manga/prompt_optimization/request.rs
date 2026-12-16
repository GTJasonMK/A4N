use std::collections::HashMap;

use a4n_api_contract::manga::{
    MANGA_PROMPT_OPTIMIZATION_PROMPT_NAME, MangaPromptOptimizationDraft,
    manga_prompt_optimization_call_key, manga_prompt_optimization_output_schema,
};
use a4n_domain::source_text_hash;
use a4n_error::AppError;
use a4n_llm_provider_contract::provider::{ChatRequest, LlmTraceContext};
use a4n_prompt::rendering::PromptRenderer;
use serde_json::json;

pub(super) async fn build_manga_prompt_optimization_request(
    prompt_renderer: &dyn PromptRenderer,
    draft: &MangaPromptOptimizationDraft,
) -> Result<ChatRequest, AppError> {
    let system_prompt = prompt_renderer
        .render_request_definition(
            "manga_records::optimize_manga_prompt",
            MANGA_PROMPT_OPTIMIZATION_PROMPT_NAME,
            &HashMap::new(),
            Some(draft.project_id),
        )
        .await?;
    let user_variables = HashMap::from([("payload".into(), json!(&draft.payload))]);
    let user_prompt = prompt_renderer
        .render_prompt_for_call(
            "manga_records::optimize_manga_prompt",
            "manga_prompt_optimization_user",
            &user_variables,
            Some(draft.project_id),
        )
        .await?;
    let mut request = ChatRequest::from_prompt_definition(
        system_prompt,
        user_prompt,
        Vec::new(),
        Some(0.25),
        None,
    )?
    .with_prompt_assembly_key("manga_records::optimize_manga_prompt")
    .with_json_schema_response_format(
        MANGA_PROMPT_OPTIMIZATION_PROMPT_NAME,
        manga_prompt_optimization_output_schema(),
        false,
    )?;
    let input_fingerprint_sha256 =
        source_text_hash(&serde_json::to_string(&request).map_err(AppError::Serialization)?);
    request = request.with_trace_context(LlmTraceContext {
        project_id: Some(draft.project_id),
        root_project_id: None,
        workflow: MANGA_PROMPT_OPTIMIZATION_PROMPT_NAME.into(),
        step_key: "optimize_manga_prompt".to_string(),
        generation_run_id: None,
        workflow_run_id: None,
        call_key: Some(manga_prompt_optimization_call_key(draft.prompt_id)),
        input_fingerprint_sha256: Some(input_fingerprint_sha256),
        context_plan_json: None,
        context_pack_refs_json: None,
    });
    Ok(request)
}

#[cfg(test)]
#[test]
fn model_contract_matrix() {
    a4n_test_support::model_contract::emit_schema(
        MANGA_PROMPT_OPTIMIZATION_PROMPT_NAME,
        manga_prompt_optimization_output_schema(),
    );
}
