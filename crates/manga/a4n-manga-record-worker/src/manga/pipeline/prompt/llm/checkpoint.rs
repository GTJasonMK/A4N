use a4n_error::AppError;
use serde_json::Value;

use super::super::contracts::MangaRestoredLlmCheckpoint;

pub(in crate::manga) async fn load_manga_restored_llm_checkpoint(
    database: &a4n_db::DbHandle,
    workflow_run_id: i64,
    call_key: &str,
    input_fingerprint_json: &Value,
) -> Result<Option<MangaRestoredLlmCheckpoint>, AppError> {
    let Some(checkpoint) = a4n_db::workflow::load_completed_llm_call_checkpoint(
        database,
        workflow_run_id,
        call_key,
        input_fingerprint_json,
    )
    .await?
    else {
        return Ok(None);
    };
    let usage = checkpoint
        .usage
        .map(serde_json::from_value)
        .transpose()
        .map_err(AppError::Serialization)?;
    Ok(Some(MangaRestoredLlmCheckpoint {
        response_text: checkpoint.response_content,
        parsed_output: checkpoint.parsed_output,
        usage,
    }))
}
