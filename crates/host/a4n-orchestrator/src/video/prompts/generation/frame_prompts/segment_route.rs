use a4n_domain::video_prompt::ChapterVideoPromptRecord;

use super::*;

impl OrchestratorContext {
    pub(in crate::video) async fn generate_chapter_segment_plan(
        &self,
        input: ChapterVideoPromptStageInput<'_, '_>,
        chunks: Option<VideoPromptChunk<'_>>,
        progress: Option<VideoPromptProgress<'_>>,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
        generate_shared_segment_plan(
            SharedSegmentPlanInput {
                service: self,
                stage: input,
            },
            chunks,
            progress,
        )
        .await
    }
}
