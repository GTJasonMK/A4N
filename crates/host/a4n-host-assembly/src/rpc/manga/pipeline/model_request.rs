use std::collections::HashMap;

use a4n_api_contract::{manga::MangaModelCall, prompt::PromptRenderPort};
use a4n_domain::manga::model_output::{
    MANGA_PIPELINE_PROMPTS, MangaPipelinePrompt, manga_pipeline_prompt,
};
use a4n_error::AppError;
use a4n_llm_context::context_aware_prompt_request;
use a4n_llm_provider_contract::provider::LlmTraceContext;
use a4n_llm_trace::context_aware_chat_request_trace_json;
use a4n_manga_record_worker_contract::MangaPreviewCallRequest;
use serde_json::{Value, json};

pub(super) fn prompt_definition(name: &str) -> Result<&'static MangaPipelinePrompt, AppError> {
    manga_pipeline_prompt(name)
        .ok_or_else(|| AppError::InvalidArgument(format!("漫画流水线提示词未注册装配调用：{name}")))
}

pub(super) async fn prepare_manga_llm_call(
    renderer: &dyn PromptRenderPort,
    project_id: i64,
    input: MangaPreviewCallRequest,
) -> Result<MangaModelCall, AppError> {
    let prompt = prompt_definition(&input.prompt_name)?;
    let system = renderer
        .render_request_definition(
            prompt.assembly_key,
            prompt.name,
            &HashMap::new(),
            Some(project_id),
        )
        .await?;
    let mut request =
        context_aware_prompt_request(system, input.user_content, Some(input.temperature), None)?
            .with_prompt_assembly_key(prompt.assembly_key)
            .with_json_schema_response_format(prompt.name, prompt.output_schema(), false)?
            .with_trace_context(LlmTraceContext {
                project_id: Some(project_id),
                root_project_id: None,
                workflow: "manga_pipeline".into(),
                step_key: input.prompt_name.clone(),
                generation_run_id: None,
                workflow_run_id: input.workflow_run_id,
                call_key: Some(input.call_key.clone()),
                input_fingerprint_sha256: None,
                context_plan_json: None,
                context_pack_refs_json: None,
            });
    let input_fingerprint = json!({
        "prompt_name": input.prompt_name,
        "project_id": project_id,
        "request": context_aware_chat_request_trace_json(&request)?,
    });
    let hash = a4n_domain::generation::canonical_json_sha256(&input_fingerprint)
        .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
    if let Some(trace) = request.trace_context.as_mut() {
        trace.input_fingerprint_sha256 = Some(hash);
    }
    Ok(MangaModelCall {
        request,
        prompt_name: input.prompt_name,
        input_fingerprint,
        call_key: input.call_key,
        call_order: input.call_order,
    })
}

pub(super) async fn manga_pipeline_prompt_fingerprint(
    renderer: &dyn PromptRenderPort,
    project_id: i64,
) -> Result<Value, AppError> {
    let variables = HashMap::new();
    let mut prompts = Vec::with_capacity(MANGA_PIPELINE_PROMPTS.len());
    for prompt in MANGA_PIPELINE_PROMPTS {
        let definition = renderer
            .render_request_definition(
                prompt.assembly_key,
                prompt.name,
                &variables,
                Some(project_id),
            )
            .await?;
        prompts.push(json!({
            "name": prompt.name,
            "sha256": a4n_domain::source_text_hash(&serde_json::to_string(&definition)?),
        }));
    }
    Ok(json!({"schema_version": 5, "prompts": prompts}))
}

#[cfg(test)]
mod tests;
