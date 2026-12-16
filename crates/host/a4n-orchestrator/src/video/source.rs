use a4n_domain::video_prompt as chapter_video_prompt;
use a4n_domain::video_prompt::ChapterVideoPromptRecord;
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

pub(super) fn validate_import_chapter_video_prompt(
    prompt: &ChapterVideoPromptRecord,
    project_id: i64,
    chapter_id: i64,
) -> Result<(), String> {
    validate_import_chapter_video_prompt_fields(
        prompt.id,
        prompt.project_id,
        prompt.chapter_id,
        &prompt.prompt_type,
        &prompt.status,
        project_id,
        chapter_id,
    )
}

pub(super) fn validate_import_chapter_video_prompt_fields(
    prompt_id: i64,
    prompt_project_id: i64,
    prompt_chapter_id: i64,
    prompt_type: &str,
    status: &str,
    project_id: i64,
    chapter_id: i64,
) -> Result<(), String> {
    if prompt_project_id != project_id {
        return Err(format!(
            "视频提示词 #{} 不属于当前项目 {}",
            prompt_id, project_id
        ));
    }
    if prompt_chapter_id != chapter_id {
        return Err(format!(
            "视频提示词 #{} 不属于当前章节 {}",
            prompt_id, chapter_id
        ));
    }
    if prompt_type != chapter_video_prompt::PROMPT_TYPE_VIDEO {
        return Err("请选择 video_prompt 类型的提示词导入视频".to_string());
    }
    if status == chapter_video_prompt::STATUS_RUNNING {
        return Err(format!("视频提示词 #{} 正在运行，不能导入视频", prompt_id));
    }
    Ok(())
}
