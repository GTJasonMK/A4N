use a4n_error::AppError;

use crate::OrchestratorContext;

use super::{ChapterVideoSource, ProjectChapterVideoSource, video_db_error};

impl OrchestratorContext {
    pub async fn project_chapter_video_source(
        &self,
        project_id: i64,
        chapter_id: i64,
        operation: &str,
        writable: bool,
    ) -> Result<ProjectChapterVideoSource, AppError> {
        let chapter = a4n_db::video::chapter_video_source(
            self.database.executor(),
            project_id,
            chapter_id,
            operation,
            writable,
        )
        .await
        .map_err(video_db_error)?;
        let source = ChapterVideoSource {
            content: chapter.content.clone(),
            summary: chapter.summary.clone(),
            analysis: chapter.analysis_data.clone(),
        };
        Ok(ProjectChapterVideoSource { chapter, source })
    }
}
