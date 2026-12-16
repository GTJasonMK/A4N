use a4n_domain::llm::LlmCallUsageTraceInput;
use serde_json::Value;

#[derive(Debug)]
pub(in crate::manga) struct MangaPromptGenerationTrace {
    pub(in crate::manga) restored_from_checkpoint: bool,
    pub(in crate::manga) prompt_name: String,
    pub(in crate::manga) response_text: String,
    pub(in crate::manga) workflow_run_id: i64,
    pub(in crate::manga) call_key: String,
    pub(in crate::manga) input_fingerprint_json: Value,
    pub(in crate::manga) usage: Option<LlmCallUsageTraceInput>,
}

pub(in crate::manga) struct MangaRestoredLlmCheckpoint {
    pub(in crate::manga) response_text: String,
    pub(in crate::manga) parsed_output: Value,
    pub(in crate::manga) usage: Option<LlmCallUsageTraceInput>,
}
