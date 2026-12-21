//! 视频提示词与阶段门禁 owner。

use a4n_domain::video_prompt::ChapterVideoPromptRecord;

use super::*;

impl VideoApplication {
    pub(in crate::context) async fn chapter_video_prompt_by_id(
        &self,
        prompt_id: i64,
    ) -> Result<Option<ChapterVideoPromptRecord>, AppError> {
        a4n_db::video::read_models::chapter_video_prompt_by_id(self.database.executor(), prompt_id)
            .await
            .map_err(video_db_error)
    }

    pub(in crate::context) async fn chapter_video_prompts_for_chapter(
        &self,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
        a4n_db::video::read_models::chapter_video_prompts_for_chapter(
            self.connection(),
            project_id,
            chapter_id,
        )
        .await
        .map_err(AppError::from)
    }

    #[cfg(test)]
    pub(in crate::context) async fn update_chapter_video_prompt_with_policy_expected(
        &self,
        prompt_id: i64,
        input: ChapterVideoPromptPatch,
        allow_downstream: bool,
        expected_updated_at: &str,
    ) -> Result<ChapterVideoPromptRecord, AppError> {
        a4n_db::video::read_models::update_chapter_video_prompt_with_policy_expected(
            self.connection(),
            prompt_id,
            input,
            allow_downstream,
            expected_updated_at,
        )
        .await
        .map_err(video_db_error)
    }
}
