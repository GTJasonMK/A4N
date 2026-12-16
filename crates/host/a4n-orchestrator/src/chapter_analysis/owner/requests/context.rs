use std::collections::HashMap;

use a4n_domain::chapter::ChapterRecord;
use a4n_domain::source_spans::source_spans_for_chapters;
use a4n_error::AppError;
use a4n_llm_context::{LlmContextLedger, context_aware_prompt_request};
use a4n_llm_provider_contract::provider::ChatRequest;
use serde_json::Value;

use a4n_prompt::rendering::PromptRenderer;

use super::super::prompt::build_chapter_analysis_stage_user_message;
use crate::source_markers::SourceMarkerMap;

mod source;
use source::{add_chapter_analysis_source_pack, chapter_analysis_dynamic_input};
mod trace;
use trace::chapter_analysis_trace_context;

pub(super) async fn build_chapter_analysis_stage_request(
    ch: &ChapterRecord,
    prompt_renderer: &dyn PromptRenderer,
    prompt_name: &str,
    instruction: &str,
    input: Value,
    output_contract: Value,
) -> Result<ChatRequest, AppError> {
    let variables = HashMap::new();
    let system_prompt = prompt_renderer
        .render_request_definition(prompt_name, prompt_name, &variables, Some(ch.project_id))
        .await?;
    let source_spans = source_spans_for_chapters(std::slice::from_ref(ch));
    let source_markers = SourceMarkerMap::from_source_spans(&source_spans)?;
    let uses_chapter_source = input.get("content").is_some();
    let dynamic_input = source_markers.encode_input(&chapter_analysis_dynamic_input(input))?;
    let user_prompt = build_chapter_analysis_stage_user_message(
        prompt_name,
        instruction,
        dynamic_input,
        output_contract,
    )?;
    // Candidate-selection stages must not acquire evidence outside their validated inputs.
    let request = if uses_chapter_source {
        let mut ledger = LlmContextLedger::new();
        add_chapter_analysis_source_pack(&mut ledger, ch, &source_spans, &source_markers)?;
        let manifest = ledger.into_manifest(user_prompt, None);
        context_aware_prompt_request(system_prompt, manifest, Some(0.2), None)?
    } else {
        ChatRequest::from_prompt_definition(
            system_prompt,
            user_prompt,
            Vec::new(),
            Some(0.2),
            None,
        )?
    };
    Ok(request
        .with_prompt_assembly_key(prompt_name)
        .with_json_schema_response_format(
            prompt_name,
            a4n_chapter_analysis::chapter_analysis_output_schema(prompt_name)
                .map_err(AppError::InvalidArgument)?,
            false,
        )?
        .with_trace_context(chapter_analysis_trace_context(ch.project_id, prompt_name)))
}
