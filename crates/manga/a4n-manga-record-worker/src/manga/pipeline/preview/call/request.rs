use a4n_db::workflow;
use a4n_error::AppError;

use super::super::contracts::{MangaPreviewCall, MangaPreviewCallInput};
use a4n_manga_record_worker_contract::MangaPreviewCallRequest;

pub(in crate::manga::pipeline::preview) async fn build_manga_preview_call(
    input: MangaPreviewCallInput<'_>,
) -> Result<MangaPreviewCall, AppError> {
    let MangaPreviewCallInput {
        database,
        prompt_name,
        workflow_run_id,
        call_key,
        call_order,
        restore_from_checkpoint,
        host,
        user_content,
        temperature,
    } = input;
    let prepared = host
        .prepare_call(MangaPreviewCallRequest {
            prompt_name: prompt_name.into(),
            workflow_run_id,
            call_key: call_key.clone(),
            call_order,
            user_content,
            temperature,
        })
        .await?;
    if restore_from_checkpoint {
        let workflow_run_id =
            workflow::required_llm_call_workflow_run_id(workflow_run_id, &call_key)
                .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
        if let Some(restored) = workflow::load_completed_llm_call_checkpoint(
            database,
            workflow_run_id,
            &call_key,
            &prepared.input_fingerprint,
        )
        .await?
        {
            restored
                .usage
                .map(serde_json::from_value::<a4n_domain::llm::LlmCallUsageTraceInput>)
                .transpose()?;
            return Ok(MangaPreviewCall::Restored {
                parsed_output: restored.parsed_output,
            });
        }
    }
    Ok(MangaPreviewCall::Ready(prepared.request))
}
