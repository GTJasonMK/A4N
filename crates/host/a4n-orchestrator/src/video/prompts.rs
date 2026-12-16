use a4n_domain::video_prompt::ChapterVideoPromptRecord;
pub(super) mod application;
pub(super) mod context;
pub(super) mod generation;
pub(super) mod json;

pub(super) mod ports;
pub(super) mod records;
pub(super) mod store;
pub(super) mod workflow;
use a4n_error::AppError;

use super::source::validate_import_chapter_video_prompt;
use super::{OrchestratorContext, video_db_error};

impl OrchestratorContext {
    pub async fn chapter_video_prompt_for_import(
        &self,
        project_id: i64,
        chapter_id: i64,
        prompt_id: i64,
    ) -> Result<ChapterVideoPromptRecord, AppError> {
        let prompt = a4n_db::video::read_models::chapter_video_prompt_by_id(
            self.database.executor(),
            prompt_id,
        )
        .await
        .map_err(video_db_error)?
        .ok_or_else(|| AppError::NotFound(format!("视频提示词不存在: {prompt_id}")))?;
        validate_import_chapter_video_prompt(&prompt, project_id, chapter_id)
            .map_err(AppError::InvalidArgument)?;
        Ok(prompt)
    }
}
