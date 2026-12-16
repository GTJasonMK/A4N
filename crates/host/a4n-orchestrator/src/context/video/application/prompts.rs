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

    pub(in crate::context) async fn ensure_frame_prompt_image_generation_allowed(
        &self,
        prompt_id: i64,
        generation_source: &str,
    ) -> Result<(), AppError> {
        a4n_db::video::prompts::consistency::ensure_frame_prompt_image_generation_allowed(
            self.connection(),
            prompt_id,
            generation_source,
        )
        .await
        .map_err(video_db_error)
    }

    pub(in crate::context) async fn effective_frame_prompt_image_reference_ids(
        &self,
        prompt_id: i64,
        generation_source: &str,
        requested_reference_image_ids: &[i64],
    ) -> Result<Vec<i64>, AppError> {
        a4n_db::video::prompts::consistency::effective_frame_prompt_image_reference_ids(
            self.connection(),
            prompt_id,
            generation_source,
            requested_reference_image_ids,
        )
        .await
        .map_err(video_db_error)
    }

    pub(in crate::context) async fn ensure_chapter_video_prompt_stage_mutable_ignoring(
        &self,
        prompt: &ChapterVideoPromptRecord,
        operation: &str,
        ignored_prompt_ids: &BTreeSet<i64>,
    ) -> Result<(), AppError> {
        a4n_db::video::prompts::consistency::ensure_chapter_video_prompt_stage_mutable_ignoring(
            self.connection(),
            prompt,
            operation,
            ignored_prompt_ids,
        )
        .await
        .map_err(video_db_error)
    }

    pub(in crate::context) async fn ensure_chapter_video_prompt_stages_mutable(
        &self,
        prompts: &[ChapterVideoPromptRecord],
        operation: &str,
    ) -> Result<(), AppError> {
        a4n_db::video::prompts::consistency::ensure_chapter_video_prompt_stages_mutable(
            self.connection(),
            prompts,
            operation,
        )
        .await
        .map_err(video_db_error)
    }
}
