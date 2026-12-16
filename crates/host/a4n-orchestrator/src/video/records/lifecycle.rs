//! 视频记录生命周期。

use super::*;
use a4n_domain::media::GeneratedVideoRecord;

impl crate::OrchestratorContext {
    pub(crate) async fn create_video_generation_record_validated(
        &self,
        input: VideoGenerationRecordInput,
    ) -> Result<GeneratedVideoRecord, a4n_error::AppError> {
        let video_record = a4n_domain::media::CreateGeneratedVideoRecordDraftInput {
            project_id: input.project_id,
            chapter_id: input.chapter_id,
            video_type: input.video_type,
            workflow_mode: input.workflow_mode,
            prompt: input.prompt,
            negative_prompt: input.negative_prompt,
            model: input.model,
            width: input.width,
            height: input.height,
            duration_secs: input.duration_secs,
            fps: input.fps,
            source_video_id: input.source_video_id,
            source_image_id: input.source_image_id,
            provider_job_id: None,
            metadata_json: input.metadata_json,
        };
        let generation_run = a4n_db::video::started_video_generation_run_input(
            &video_record,
            &input.step_key,
            &input.title,
            input.provider_backend,
            input.prompt_template_name.as_deref(),
            input.provider_request_snapshot,
        );
        match input.prompt_id {
            Some(prompt_id) => {
                self.create_prompt_video_record_with_generation_run_validated(
                    video_record,
                    generation_run,
                    prompt_id,
                )
                .await
            }
            None => {
                self.create_video_record_with_generation_run_validated(video_record, generation_run)
                    .await
            }
        }
    }

    pub async fn delete_video_record_for_user(
        &self,
        user_id: i64,
        video_id: i64,
    ) -> Result<VideoRecordDeleteResult, AppError> {
        let project_ids = self.missing_video_reference_project_ids(video_id).await?;
        if project_ids.is_empty() {
            return Err(AppError::NotFound("视频不存在".to_string()));
        }
        self.verify_project_permissions(
            &project_ids,
            user_id,
            a4n_domain::collaboration::ProjectAccessRole::Editor,
        )
        .await?;
        self.delete_video_record_validated(video_id).await
    }

    pub async fn delete_video_record_validated(
        &self,
        video_id: i64,
    ) -> Result<VideoRecordDeleteResult, AppError> {
        let db = self.database.executor();
        let cleanup =
            if let Some(existing) = a4n_db::video::generated_video_by_id(db, video_id).await? {
                if a4n_db::video::generated_video_is_pushed_source(db, &existing).await? {
                    return Err(AppError::InvalidArgument(
                        "该视频片段已推送到成片后处理，不能删除".to_string(),
                    ));
                }
                if let Some(run) = self
                    .latest_workflow_run_by_business_key(&format!("video_provider_job:{video_id}"))
                    .await?
                {
                    self.cancel_workflow_run_and_interrupt_videos(run.id, "关联视频已删除")
                        .await?;
                }
                self.delete_video_tail_frame_assets(video_id).await?;
                self.delete_generated_video_record_with_cleanup(video_id)
                    .await?
            } else {
                self.delete_missing_generated_video_references(video_id)
                    .await?
            };
        let mut updated_prompts = Vec::with_capacity(cleanup.updated_prompt_ids.len());
        let mut deleted_prompt_ids = Vec::new();
        for prompt_id in &cleanup.updated_prompt_ids {
            match self.chapter_video_prompt(*prompt_id).await {
                Ok(prompt) => updated_prompts.push(ChapterVideoPromptSummary::from(&prompt)),
                Err(AppError::NotFound(_)) => deleted_prompt_ids.push(*prompt_id),
                Err(error) => return Err(error),
            }
        }
        let updated_videos = self
            .generated_videos_by_ids(&cleanup.updated_video_ids)
            .await?;
        let found_video_ids = updated_videos
            .iter()
            .map(|video| video.id)
            .collect::<HashSet<_>>();
        let mut deleted_video_ids = vec![video_id];
        deleted_video_ids.extend(
            cleanup
                .updated_video_ids
                .into_iter()
                .filter(|id| !found_video_ids.contains(id)),
        );
        Ok(VideoRecordDeleteResult {
            deleted_video_ids,
            deleted_prompt_ids,
            updated_prompts,
            updated_videos: updated_videos
                .iter()
                .map(super::generated_video_summary)
                .collect(),
        })
    }
}
