use std::collections::HashMap;

use a4n_error::AppError;
use a4n_llm_context::{
    COMPRESSION_FULL_RAW, LlmContextLedger, LlmContextLedgerPackDraft, LlmContextLedgerPackInput,
    context_aware_prompt_request,
};
use a4n_llm_provider_contract::ChatRequest;
use a4n_prompt::rendering::PromptRenderer;
use serde_json::{Value, json};

pub(super) async fn build_stage_request(
    renderer: &dyn PromptRenderer,
    project_id: i64,
    name: &str,
    marked_projection: &Value,
    task: String,
) -> Result<ChatRequest, AppError> {
    let definition = renderer
        .render_request_definition(
            "GalgamePipelineRunner.run",
            name,
            &HashMap::new(),
            Some(project_id),
        )
        .await?;
    let mut ledger = LlmContextLedger::new();
    ledger.add_pack(LlmContextLedgerPackInput {
        scope_kind: "chapter".into(),
        pack_kind: "galgame_adaptation_projection".into(),
        source_refs_json: None,
        config_identity_json: json!({"contract":"galgame_context_v1"}),
        required: true,
        stable_prefix: true,
        variants: vec![LlmContextLedgerPackDraft::new(
            COMPRESSION_FULL_RAW,
            marked_projection.clone(),
        )],
    })?;
    context_aware_prompt_request(
        definition,
        ledger.into_manifest(task, None),
        Some(0.25),
        None,
    )?
    .with_prompt_assembly_key("GalgamePipelineRunner.run")
    .with_json_schema_response_format(name, super::galgame_output_schema(name)?, false)
}
