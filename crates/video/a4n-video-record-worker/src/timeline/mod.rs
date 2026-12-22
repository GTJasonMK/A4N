use std::{borrow::Cow, collections::HashMap};

use a4n_api_contract::video::{
    CommitInsertedSegmentDraftInput, DeleteInsertedSegmentInput, GetVideoTimelineInput,
    MoveInsertedSegmentInput, VideoTimelineItemKind as ApiItemKind,
    VideoTimelineItemStatus as ApiItemStatus, VideoTimelineItemSummary, VideoTimelineSummary,
};
use a4n_db::video::{ChapterVideoPromptTimelineRecord, VideoTimelineSnapshot};
use a4n_domain::chapter::ChapterRecord;
use a4n_domain::collaboration::ProjectAccessRole;
use a4n_domain::media::GeneratedVideoRecord;
use a4n_domain::video_prompt::{self as chapter_video_prompt, ChapterVideoPromptSummary};
use a4n_domain::video_timeline::{
    NativeVideoTimelineKey, VideoTimelineGap, VideoTimelineItemRecord, timeline_gap_index,
};
use a4n_domain::workflow::WORKFLOW_STATUS_COMPLETED;
use a4n_domain::{prompt_language::PromptOutputLanguage, source_text_hash};
use a4n_error::AppError;
use a4n_video_contract::{
    VIDEO_EXECUTION_CONTRACT_EPOCH, VIDEO_SEGMENT_EXECUTION_RECIPE_V1,
    VideoSegmentExecutionRecipeV1, VideoSegmentGuidanceModeV1, VideoSegmentPlanV2,
    prompt_text::InsertedSegmentDraft,
    timeline::{
        INSERTED_SEGMENT_CHECKPOINT_KEY, INSERTED_SEGMENT_SOURCE_PROMPT_TYPE,
        INSERTED_SEGMENT_WORKFLOW_KIND, VIDEO_TIMELINE_SCOPE_TABLE, current_timeline_item_video_id,
        inserted_segment_workflow_mode, timeline_revision_conflict, video_matches_timeline_item,
    },
    video_segment_recipes_for_plan_from_metadata,
};
use a4n_video_host_contract::preparation::{
    PrepareVideoPromptSourceInput, PreparedVideoPromptSource, VideoPromptMaterialSource,
};
use a4n_workflow_core::ensure_checkpoint_parsed_output_matches;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::VideoRecordApplication;

mod ports;
pub use ports::PublishChapterVideoPromptsInput;

impl VideoRecordApplication {
    pub(super) async fn list_video_prompt_summaries(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<Vec<ChapterVideoPromptSummary>, AppError> {
        self.verify_editor(project_id, user_id).await?;
        self.chapter_source(project_id, chapter_id, "查看视频提示词", false)
            .await?;
        let prompts = a4n_db::video::read_models::chapter_video_prompts_for_chapter(
            self.database.connection(),
            project_id,
            chapter_id,
        )
        .await?;
        let mut result = Vec::with_capacity(prompts.len());
        for prompt in prompts {
            let prompt = a4n_db::video::read_models::with_video_plan_source_sync(
                self.database.connection(),
                prompt,
            )
            .await
            .map_err(AppError::from)?;
            result.push(ChapterVideoPromptSummary::from(&prompt));
        }
        Ok(result)
    }

    pub(super) async fn prepare_video_prompt_source(
        &self,
        user_id: i64,
        input: PrepareVideoPromptSourceInput,
    ) -> Result<PreparedVideoPromptSource, AppError> {
        self.verify_editor(input.project_id, user_id).await?;
        let chapter = self
            .chapter_source(
                input.project_id,
                input.chapter_id,
                "准备视频提示词章节正文",
                input.writable,
            )
            .await?;
        let title = chapter
            .title
            .as_deref()
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .ok_or_else(|| {
                AppError::InvalidArgument(format!(
                    "第 {} 章缺少标题，无法生成视频提示词",
                    chapter.chapter_number
                ))
            })?;
        let mut variables = HashMap::from([
            ("project_id".into(), json!(input.project_id)),
            ("chapter_id".into(), json!(input.chapter_id)),
            ("chapter_number".into(), json!(chapter.chapter_number)),
            ("chapter_title".into(), json!(title)),
            ("chapter_status".into(), json!(&chapter.status)),
            (
                "source_content_sha256".into(),
                json!(source_text_hash(&chapter.content)),
            ),
            (
                "duration_secs_options".into(),
                json!(&input.duration_secs_options),
            ),
            (
                "video_library_image_ids".into(),
                json!(&input.video_library_image_ids),
            ),
        ]);
        if let Some(summary) = chapter
            .summary
            .as_deref()
            .map(str::trim)
            .filter(|summary| !summary.is_empty())
        {
            variables.insert("chapter_summary".into(), json!(summary));
        }
        if let Some(analysis) = chapter.analysis_data.as_ref() {
            variables.insert("chapter_analysis".into(), analysis.clone());
            if let Some(compressed) = analysis
                .get("summaries")
                .and_then(|value| value.get("compressed"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                variables.insert("chapter_analysis_summary".into(), json!(compressed));
            }
        }
        if let Some(capability) = input.duration_capability {
            variables.insert("video_duration_capability".into(), capability);
        }
        Ok(PreparedVideoPromptSource {
            source: VideoPromptMaterialSource {
                content: Cow::Owned(chapter.content.clone()),
                summary: chapter.summary.clone().map(Cow::Owned),
                analysis: chapter.analysis_data.clone().map(Cow::Owned),
            },
            variables,
        })
    }

    pub(super) async fn verify_editor(
        &self,
        project_id: i64,
        user_id: i64,
    ) -> Result<(), AppError> {
        a4n_db::collaboration::verify_project_permission(
            self.database.connection(),
            project_id,
            user_id,
            ProjectAccessRole::Editor,
        )
        .await?;
        Ok(())
    }

    pub(super) async fn chapter_source(
        &self,
        project_id: i64,
        chapter_id: i64,
        operation: &str,
        writable: bool,
    ) -> Result<ChapterRecord, AppError> {
        a4n_db::video::chapter_video_source(
            self.database.connection(),
            project_id,
            chapter_id,
            operation,
            writable,
        )
        .await
        .map_err(AppError::from)
    }

    async fn current_shared_segment_plan_optional(
        &self,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<Option<a4n_domain::video_prompt::ChapterVideoPromptRecord>, AppError> {
        let source = self
            .chapter_source(project_id, chapter_id, "读取当前共享片段规划", false)
            .await?;
        self.shared_segment_plan_for_source(
            project_id,
            chapter_id,
            &source_text_hash(&source.content),
        )
        .await
    }

    pub(super) async fn shared_segment_plan_for_source(
        &self,
        project_id: i64,
        chapter_id: i64,
        source_hash: &str,
    ) -> Result<Option<a4n_domain::video_prompt::ChapterVideoPromptRecord>, AppError> {
        a4n_db::video::read_models::completed_shared_segment_plan_for_source_hash(
            self.database.executor(),
            project_id,
            chapter_id,
            source_hash,
        )
        .await
        .map_err(AppError::from)
    }

    pub(super) async fn stored_video_timeline_snapshot(
        &self,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<VideoTimelineSnapshot, AppError> {
        let timeline = a4n_db::video::chapter_video_timeline_by_scope(
            self.database.connection(),
            project_id,
            chapter_id,
            chapter_video_prompt::WORKFLOW_MODE_SHARED_SEGMENT_PLAN,
        )
        .await?
        .ok_or_else(|| AppError::InvalidArgument("当前章节不存在插入片段时间线".into()))?;
        Ok(
            a4n_db::video::chapter_video_timeline_snapshot(self.database.connection(), timeline.id)
                .await?,
        )
    }

    pub(super) async fn generated_images_for_video_prompt_references(
        &self,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<Vec<a4n_domain::media::GeneratedImageReferenceRecord>, AppError> {
        a4n_db::video::read_models::generated_images_for_video_prompt_references(
            self.database.connection(),
            project_id,
            chapter_id,
        )
        .await
        .map_err(AppError::from)
    }

    async fn load_inserted_segment_snapshot(
        &self,
        project_id: i64,
        chapter_id: i64,
        timeline_id: i64,
    ) -> Result<VideoTimelineSnapshot, AppError> {
        let snapshot =
            a4n_db::video::chapter_video_timeline_snapshot(self.database.connection(), timeline_id)
                .await?;
        if snapshot.timeline.project_id != project_id || snapshot.timeline.chapter_id != chapter_id
        {
            return Err(AppError::InvalidArgument(
                "插入片段时间线不属于当前项目章节".to_string(),
            ));
        }
        if snapshot.timeline.workflow_mode
            != chapter_video_prompt::WORKFLOW_MODE_SHARED_SEGMENT_PLAN
        {
            return Err(AppError::InvalidArgument(
                "插入片段只支持当前共享片段规划时间线".to_string(),
            ));
        }
        Ok(snapshot)
    }
}

include!("application.rs");
include!("inserted.rs");

#[cfg(test)]
mod tests;
