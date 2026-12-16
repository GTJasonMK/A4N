use super::*;

/// Host-facing read boundary for persisted chapter video prompts.
///
/// Chapter ownership, authorization and ORM projection stay in the video
/// owner; Runtime only routes stable summaries.
#[async_trait::async_trait]
pub trait VideoPromptReadApplicationPort: Send + Sync {
    async fn list_chapter(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<Vec<ChapterVideoPromptSummary>, a4n_error::AppError>;

    async fn validate_project_chapter_source(
        &self,
        project_id: i64,
        chapter_id: i64,
        operation: &str,
        writable: bool,
    ) -> Result<(), a4n_error::AppError>;
}

/// Host-facing read/write boundary for the chapter video timeline.
///
/// Timeline revision and ordering rules stay in the video owner; Runtime only
/// routes the stable timeline contract.
#[async_trait::async_trait]
pub trait VideoPromptTimelineApplicationPort: Send + Sync {
    async fn get_video_timeline(
        &self,
        user_id: i64,
        input: GetVideoTimelineInput,
    ) -> Result<VideoTimelineSummary, a4n_error::AppError>;

    async fn commit_inserted_segment_draft(
        &self,
        user_id: i64,
        input: CommitInsertedSegmentDraftInput,
    ) -> Result<VideoTimelineSummary, a4n_error::AppError>;

    async fn move_video_timeline_item(
        &self,
        user_id: i64,
        input: MoveInsertedSegmentInput,
    ) -> Result<VideoTimelineSummary, a4n_error::AppError>;

    async fn delete_video_timeline_item(
        &self,
        user_id: i64,
        input: DeleteInsertedSegmentInput,
    ) -> Result<VideoTimelineSummary, a4n_error::AppError>;
}

/// Video owner for segment-plan drafts and persisted execution recipes.
#[async_trait::async_trait]
pub trait VideoSegmentPlanApplicationPort: Send + Sync {
    async fn update_chapter_video_segment_plan(
        &self,
        user_id: i64,
        prompt_id: i64,
        input: UpdateChapterVideoSegmentPlanInput,
    ) -> Result<ChapterVideoPromptSummary, a4n_error::AppError>;

    async fn load_video_segment_plan_draft(
        &self,
        user_id: i64,
        input: LoadVideoSegmentPlanDraftInput,
    ) -> Result<VideoSegmentPlanDraftSummary, a4n_error::AppError>;

    async fn update_video_segment_plan_draft_recipe(
        &self,
        user_id: i64,
        input: UpdateVideoSegmentPlanDraftRecipeInput,
    ) -> Result<(), a4n_error::AppError>;

    async fn update_chapter_video_segment_recipe(
        &self,
        user_id: i64,
        prompt_id: i64,
        recipe: VideoSegmentExecutionRecipeV1,
    ) -> Result<Vec<VideoSegmentExecutionRecipeV1>, a4n_error::AppError>;
}

/// Commands exposed to the Host. Model execution supplies the prompt renderer.
#[async_trait::async_trait]
pub trait VideoPromptMutationApplicationPort: Send + Sync {
    async fn update_chapter_video_prompt(
        &self,
        user_id: i64,
        prompt_id: i64,
        input: UpdateChapterVideoPromptInput,
    ) -> Result<VideoPromptUpdateResult, a4n_error::AppError>;

    async fn delete_chapter_video_prompt(
        &self,
        user_id: i64,
        prompt_id: i64,
        downstream_strategy: DownstreamConflictStrategy,
    ) -> Result<VideoPromptDeleteResult, a4n_error::AppError>;

    async fn optimize_chapter_video_prompt(
        &self,
        user_id: i64,
        prompt_id: i64,
        input: OptimizeChapterVideoPromptInput,
        prompt_renderer: &dyn crate::prompt::PromptRenderPort,
    ) -> Result<VideoPromptUpdateResult, a4n_error::AppError>;
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum VideoPromptMutation {
    Update {
        input: UpdateChapterVideoPromptInput,
    },
    Delete {
        downstream_strategy: DownstreamConflictStrategy,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct VideoPromptMutationOutcome {
    pub prompt: Option<ChapterVideoPromptSummary>,
    pub deletion: VideoPromptDeletionEffects,
    pub cancelled_workflows: Vec<crate::workflow::WorkflowCancellationResult>,
}

pub const VIDEO_PROMPT_DEPENDENCY_VIDEO_DELETION_REASON: &str = "关联视频已删除";

#[async_trait::async_trait]
pub trait VideoPromptWritePort: Send + Sync {
    async fn optimize_video_prompt(
        &self,
        user_id: i64,
        prompt_id: i64,
        input: OptimizeChapterVideoPromptInput,
        host: &mut dyn a4n_video_host_contract::prompt_optimization::VideoPromptOptimizationHost,
    ) -> Result<VideoPromptMutationOutcome, a4n_error::AppError>;

    async fn mutate_video_prompt(
        &self,
        user_id: i64,
        prompt_id: i64,
        mutation: VideoPromptMutation,
    ) -> Result<VideoPromptMutationOutcome, a4n_error::AppError>;
}
