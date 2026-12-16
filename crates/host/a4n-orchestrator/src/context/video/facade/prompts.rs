//! 视频提示词 facade。

use a4n_domain::video_prompt::ChapterVideoPromptRecord;

use super::*;

impl OrchestratorContext {
    pub(crate) async fn chapter_video_prompt(
        &self,
        prompt_id: i64,
    ) -> Result<ChapterVideoPromptRecord, AppError> {
        self.video
            .chapter_video_prompt_by_id(prompt_id)
            .await?
            .ok_or_else(|| AppError::NotFound("视频提示词不存在".to_string()))
    }

    pub(crate) async fn chapter_video_prompts_for_chapter(
        &self,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
        self.video
            .chapter_video_prompts_for_chapter(project_id, chapter_id)
            .await
    }

    #[cfg(test)]
    pub(crate) async fn update_chapter_video_prompt_with_policy_expected(
        &self,
        prompt_id: i64,
        input: ChapterVideoPromptPatch,
        allow_downstream: bool,
        expected_updated_at: &str,
    ) -> Result<ChapterVideoPromptRecord, AppError> {
        self.video
            .update_chapter_video_prompt_with_policy_expected(
                prompt_id,
                input,
                allow_downstream,
                expected_updated_at,
            )
            .await
    }

    pub(crate) async fn ensure_frame_prompt_image_generation_allowed(
        &self,
        prompt_id: i64,
        generation_source: &str,
    ) -> Result<(), AppError> {
        self.video
            .ensure_frame_prompt_image_generation_allowed(prompt_id, generation_source)
            .await
    }

    pub(crate) async fn effective_frame_prompt_image_reference_ids(
        &self,
        prompt_id: i64,
        generation_source: &str,
        requested_reference_image_ids: &[i64],
    ) -> Result<Vec<i64>, AppError> {
        self.video
            .effective_frame_prompt_image_reference_ids(
                prompt_id,
                generation_source,
                requested_reference_image_ids,
            )
            .await
    }

    pub(crate) async fn ensure_prompt_stage_mutable_ignoring(
        &self,
        prompt: &ChapterVideoPromptRecord,
        operation: &str,
        ignored_prompt_ids: &BTreeSet<i64>,
    ) -> Result<(), AppError> {
        self.video
            .ensure_chapter_video_prompt_stage_mutable_ignoring(
                prompt,
                operation,
                ignored_prompt_ids,
            )
            .await
    }

    pub(crate) async fn ensure_prompt_stages_mutable(
        &self,
        prompts: &[ChapterVideoPromptRecord],
        operation: &str,
    ) -> Result<(), AppError> {
        self.video
            .ensure_chapter_video_prompt_stages_mutable(prompts, operation)
            .await
    }
}
