use super::super::contracts::LlmContextManifest;
use super::super::manifest::{render_context_manifest_user_content, validate_context_manifest};
use a4n_error::AppError;
use a4n_llm_provider_contract::provider::ChatRequest;

pub fn context_aware_prompt_request(
    definition: a4n_domain::prompt::PromptDefinition,
    manifest: LlmContextManifest,
    temperature: Option<f32>,
    max_tokens: Option<usize>,
) -> Result<ChatRequest, AppError> {
    context_aware_prompt_request_with_history(
        definition,
        manifest,
        Vec::new(),
        temperature,
        max_tokens,
    )
}

pub fn context_aware_prompt_request_with_history(
    definition: a4n_domain::prompt::PromptDefinition,
    manifest: LlmContextManifest,
    history: Vec<a4n_llm_provider_contract::provider::ChatMessage>,
    temperature: Option<f32>,
    max_tokens: Option<usize>,
) -> Result<ChatRequest, AppError> {
    validate_context_manifest(&manifest)?;
    let input = render_context_manifest_user_content(&manifest, &[])?;
    Ok(
        ChatRequest::from_prompt_definition(definition, input, history, temperature, max_tokens)?
            .with_context_manifest_json(
                serde_json::to_value(&manifest).map_err(AppError::Serialization)?,
            ),
    )
}
