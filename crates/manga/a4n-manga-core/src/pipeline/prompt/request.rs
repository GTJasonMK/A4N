use std::collections::HashMap;

use a4n_error::AppError;
use a4n_llm_context::{LlmContextManifest, context_aware_prompt_request};
use a4n_llm_provider_contract::provider::{ChatRequest, LlmTraceContext};
use serde_json::{Value, json};

use a4n_llm_trace::context_aware_chat_request_trace_json;
use a4n_prompt_contract::rendering::PromptRenderer;

async fn build_manga_chat_request(
    prompt_renderer: &dyn PromptRenderer,
    prompt_name: &str,
    project_id: i64,
    variables: &HashMap<String, Value>,
    user_content: LlmContextManifest,
    temperature: f32,
) -> Result<ChatRequest, AppError> {
    let call_key = manga_pipeline_prompt_assembly_call_key(prompt_name)?;
    let sys = prompt_renderer
        .render_request_definition(call_key, prompt_name, variables, Some(project_id))
        .await?;
    Ok(
        context_aware_prompt_request(sys, user_content, Some(temperature), None)?
            .with_prompt_assembly_key(call_key)
            .with_json_schema_response_format(
                prompt_name,
                super::super::output_schema(prompt_name)?,
                false,
            )?
            .with_trace_context(LlmTraceContext {
                project_id: Some(project_id),
                root_project_id: None,
                workflow: MANGA_PIPELINE_WORKFLOW.to_string(),
                step_key: prompt_name.to_string(),
                generation_run_id: None,
                workflow_run_id: None,
                call_key: None,
                input_fingerprint_sha256: None,
                context_plan_json: None,
                context_pack_refs_json: None,
            }),
    )
}

pub async fn prepare_manga_llm_call(
    input: MangaLlmCallInput<'_>,
) -> Result<MangaPreparedLlmCall, AppError> {
    let MangaLlmCallInput {
        prompt_renderer,
        prompt_name,
        project_id,
        workflow_run_id,
        call_key,
        call_order,
        variables,
        user_content,
        temperature,
    } = input;
    let mut request = build_manga_chat_request(
        prompt_renderer,
        prompt_name,
        project_id,
        variables,
        user_content,
        temperature,
    )
    .await?;
    if let Some(trace_context) = request.trace_context.as_mut() {
        trace_context.workflow_run_id = workflow_run_id;
        trace_context.call_key = Some(call_key.clone());
    }
    let fingerprint_request_json = context_aware_chat_request_trace_json(&request)?;
    let input_fingerprint_json = json!({
        "prompt_name": prompt_name,
        "project_id": project_id,
        "request": fingerprint_request_json,
    });
    let input_fingerprint_sha256 =
        a4n_domain::generation::canonical_json_sha256(&input_fingerprint_json)
            .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
    if let Some(trace_context) = request.trace_context.as_mut() {
        trace_context.input_fingerprint_sha256 = Some(input_fingerprint_sha256);
    }
    Ok(MangaPreparedLlmCall {
        request,
        call_key,
        call_order,
        input_fingerprint_json,
    })
}

pub const MANGA_PIPELINE_WORKFLOW: &str = "manga_pipeline";
pub const MANGA_PIPELINE_PROMPT_NAMES: &[&str] = &[
    "manga_preprocessing_facts",
    "manga_preprocessing_speech",
    "manga_preprocessing_visuals",
    "manga_preprocessing_synthesis",
    "manga_page_outline",
    "manga_page_content",
    "manga_page_adaptation_plan",
    "manga_page_storyboard",
    "manga_page_reference_discovery",
    "manga_page_drawing_prompt",
];

pub fn manga_pipeline_prompt_assembly_call_key(
    prompt_name: &str,
) -> Result<&'static str, AppError> {
    match prompt_name {
        "manga_preprocessing_facts"
        | "manga_preprocessing_speech"
        | "manga_preprocessing_visuals"
        | "manga_preprocessing_synthesis" => Ok("OrchestratorContext.run_manga_preprocessing"),
        "manga_page_outline" | "manga_page_content" => Ok("MangaPipeline.generate_page_prompts"),
        "manga_page_adaptation_plan"
        | "manga_page_storyboard"
        | "manga_page_reference_discovery"
        | "manga_page_drawing_prompt" => Ok("MangaPipeline.process_page"),
        _ => Err(AppError::InvalidArgument(format!(
            "漫画流水线提示词未注册装配调用：{prompt_name}"
        ))),
    }
}

pub struct MangaPreparedLlmCall {
    pub request: ChatRequest,
    pub call_key: String,
    pub call_order: i32,
    pub input_fingerprint_json: Value,
}

pub struct MangaLlmCallInput<'a> {
    pub prompt_renderer: &'a dyn PromptRenderer,
    pub prompt_name: &'a str,
    pub project_id: i64,
    pub workflow_run_id: Option<i64>,
    pub call_key: String,
    pub call_order: i32,
    pub variables: &'a HashMap<String, Value>,
    pub user_content: a4n_llm_context::LlmContextManifest,
    pub temperature: f32,
}
