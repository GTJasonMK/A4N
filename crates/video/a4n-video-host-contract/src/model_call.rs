use std::collections::HashMap;

use a4n_domain::prompt_language::PromptOutputLanguage;
use a4n_domain::source_text_hash;
use a4n_error::AppError;
use a4n_llm_context::{
    COMPRESSION_FULL_RAW, LlmContextLedger, LlmContextLedgerPackDraft, LlmContextLedgerPackInput,
    LlmContextManifest,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::prompt_context::PreparedVideoPromptContext;

/// The Worker chooses the model input and its checkpoint identity. The Host renders
/// the user template and records the actual template versions before executing it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoModelCall {
    pub prompt_name: String,
    pub variables: HashMap<String, Value>,
    pub context_manifest: LlmContextManifest,
    pub user_context: PreparedVideoPromptContext,
    pub prompt_dependencies: Vec<String>,
    pub fingerprint_extra: Value,
    pub call_key: String,
    pub call_order: i32,
    pub temperature: f32,
    pub checkpoint_context: String,
}

#[async_trait::async_trait]
pub trait VideoModelValidator: Send {
    /// Validate the model output and return its canonical checkpoint representation.
    async fn validate(&mut self, raw: &str) -> Result<Value, AppError>;
}

#[async_trait::async_trait]
impl<F> VideoModelValidator for F
where
    F: FnMut(&str) -> Result<Value, AppError> + Send,
{
    async fn validate(&mut self, raw: &str) -> Result<Value, AppError> {
        self(raw)
    }
}

pub struct VideoContextPreviousOutput<'a> {
    pub pack_kind: &'a str,
    pub source_name: &'a str,
    pub parsed_output: &'a Value,
}

const VIDEO_CONTEXT_SCOPE: &str = "chapter";
const VIDEO_CONTEXT_LEDGER_VERSION: &str = "video_context_ledger_v1";

pub fn build_video_context_packs(
    content: &str,
    previous_outputs: &[VideoContextPreviousOutput<'_>],
    project_context: Option<&Value>,
    dynamic_user_content: String,
) -> Result<LlmContextManifest, AppError> {
    let mut ledger = LlmContextLedger::new();
    let content_sha256 = source_text_hash(content);
    ledger.add_pack(LlmContextLedgerPackInput {
        scope_kind: VIDEO_CONTEXT_SCOPE.into(),
        pack_kind: "video_chapter_source".into(),
        source_refs_json: Some(json!({"content_sha256": content_sha256})),
        config_identity_json: json!({
            "ledger_version": VIDEO_CONTEXT_LEDGER_VERSION,
            "kind": "chapter_source_public",
            "content_sha256": content_sha256
        }),
        required: true,
        stable_prefix: true,
        variants: vec![LlmContextLedgerPackDraft::new(
            COMPRESSION_FULL_RAW,
            json!({"content": content}),
        )],
    })?;
    for output in previous_outputs {
        ledger.add_pack(LlmContextLedgerPackInput {
            scope_kind: VIDEO_CONTEXT_SCOPE.into(),
            pack_kind: output.pack_kind.into(),
            source_refs_json: Some(json!({"source_name": output.source_name})),
            config_identity_json: json!({
                "ledger_version": VIDEO_CONTEXT_LEDGER_VERSION,
                "source_name": output.source_name,
                "pack_kind": output.pack_kind,
            }),
            required: true,
            stable_prefix: true,
            variants: vec![LlmContextLedgerPackDraft::new(
                COMPRESSION_FULL_RAW,
                output.parsed_output.clone(),
            )],
        })?;
    }
    if let Some(context) = project_context.filter(|value| {
        !value.is_null()
            && !value.as_array().is_some_and(Vec::is_empty)
            && !value.as_object().is_some_and(serde_json::Map::is_empty)
    }) {
        ledger.add_pack(LlmContextLedgerPackInput {
            scope_kind: VIDEO_CONTEXT_SCOPE.into(),
            pack_kind: "video_project_context".into(),
            source_refs_json: None,
            config_identity_json: json!({"ledger_version": VIDEO_CONTEXT_LEDGER_VERSION, "kind": "project_context"}),
            required: true,
            stable_prefix: true,
            variants: vec![LlmContextLedgerPackDraft::new(COMPRESSION_FULL_RAW, context.clone())],
        })?;
    }
    Ok(ledger.into_manifest(dynamic_user_content, None))
}

pub fn video_prompt_variables(
    variables: &HashMap<String, Value>,
    style: &str,
    language: PromptOutputLanguage,
    duration_secs: i32,
    aspect_ratio: &str,
    reference_ids: &Value,
    available_assets: &Value,
) -> HashMap<String, Value> {
    let mut vars = variables.clone();
    vars.insert("style".into(), json!(style));
    vars.insert("prompt_output_language".into(), json!(language.as_str()));
    vars.insert(
        "prompt_output_language_instruction".into(),
        json!(language.instruction()),
    );
    vars.insert("duration_secs".into(), json!(duration_secs));
    vars.insert("aspect_ratio".into(), json!(aspect_ratio));
    vars.insert("reference_image_ids".into(), reference_ids.clone());
    vars.insert("available_video_assets".into(), available_assets.clone());
    vars
}
