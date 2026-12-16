use a4n_error::AppError;

use crate::video::OrchestratorContext;
use crate::video::prompts::store::PromptWorkflowMode;

use super::queries::{ignored_prompt_ids_by_types, segment_plan_rows};

pub(in crate::video::prompts::generation::frame_prompts) async fn ensure_segment_plan_generation_can_start(
    service: &OrchestratorContext,
    project_id: i64,
    chapter_id: i64,
    workflow_mode: PromptWorkflowMode,
    prompt_type: &str,
    ignored_downstream_prompt_types: &[&str],
) -> Result<(), AppError> {
    let ignored_prompt_ids = ignored_prompt_ids_by_types(
        service,
        project_id,
        chapter_id,
        ignored_downstream_prompt_types,
        true,
    )
    .await?;
    let existing = segment_plan_rows(
        service,
        project_id,
        chapter_id,
        workflow_mode,
        prompt_type,
        true,
    )
    .await?
    .into_iter()
    .next();
    if let Some(row) = existing {
        service
            .ensure_prompt_stage_mutable_ignoring(&row, "重新生成", &ignored_prompt_ids)
            .await?;
    }
    Ok(())
}
