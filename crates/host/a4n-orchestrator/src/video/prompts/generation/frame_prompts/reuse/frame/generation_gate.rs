use a4n_domain::prompt_language::{PromptOutputLanguage, metadata_matches_prompt_output_language};
use a4n_domain::video_prompt as chapter_video_prompt;
use a4n_error::AppError;

use crate::video::OrchestratorContext;
use crate::video::prompts::store::PromptWorkflowMode;

pub(in crate::video::prompts::generation::frame_prompts) async fn ensure_video_prompt_generation_can_start(
    service: &OrchestratorContext,
    project_id: i64,
    chapter_id: i64,
    workflow_mode: PromptWorkflowMode,
    shot_number: i32,
    label: &str,
    prompt_output_language: PromptOutputLanguage,
    execution_identity: &serde_json::Value,
) -> Result<(), AppError> {
    let rows = a4n_db::video::chapter_video_prompt_workflow_shot_records(
        service.database.executor(),
        project_id,
        chapter_id,
        workflow_mode.as_str(),
        chapter_video_prompt::PROMPT_TYPE_VIDEO,
        shot_number,
    )
    .await
    .map_err(AppError::from)?;
    for row in rows {
        if !metadata_matches_prompt_output_language(
            row.metadata_json.as_ref(),
            prompt_output_language,
        ) || !crate::video::prompts::records::video_execution_segment_lineage_matches(
            row.metadata_json.as_ref(),
            execution_identity,
        ) {
            continue;
        }
        if row.status == chapter_video_prompt::STATUS_RUNNING {
            return Err(AppError::InvalidArgument(format!(
                "当前章节已有{label}正在运行，不能重新生成视频提示词"
            )));
        }
        let row = a4n_db::video::read_models::chapter_video_prompt_from_model(row);
        service
            .ensure_prompt_stage_mutable(&row, "重新生成")
            .await?;
    }
    Ok(())
}
