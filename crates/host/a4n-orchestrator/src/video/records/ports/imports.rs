//! 视频导入 ports。

use super::*;
use a4n_video_host_contract::preparation::PrepareAssemblyInsertInput;
use async_trait::async_trait;

#[async_trait]
impl ChapterVideoImportApplicationPort for crate::OrchestratorContext {
    async fn create_imported_chapter_video_record(
        &self,
        project_id: i64,
        chapter_id: i64,
        prompt_id: i64,
        facts: ImportedVideoRecordFacts<'_>,
    ) -> Result<VideoImportRecordSummary, AppError> {
        let prepared = self
            .create_imported_chapter_video_record_validated(
                project_id, chapter_id, prompt_id, facts,
            )
            .await?;
        Ok(video_import_record_summary(
            &prepared.video,
            Some(prepared.prompt.id),
        ))
    }
}

#[async_trait]
impl AssemblyVideoImportApplicationPort for crate::OrchestratorContext {
    async fn create_imported_assembly_insert_video_record(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
        workflow_mode: &str,
        insert_after_video_id: Option<i64>,
        facts: ImportedVideoRecordFacts<'_>,
    ) -> Result<VideoImportRecordSummary, AppError> {
        let prepared = self
            .video_preparation
            .prepare_assembly_insert(
                user_id,
                PrepareAssemblyInsertInput {
                    project_id,
                    chapter_id,
                    workflow_mode: workflow_mode.to_string(),
                    insert_after_video_id,
                    metadata: serde_json::json!({
                        "assembly_insert": {
                            "source_file_name": facts.source_file_name,
                            "source_extension": facts.source_extension,
                            "imported_at": facts.imported_at,
                        }
                    }),
                },
            )
            .await?;
        let anchor_label = insert_after_video_id
            .map(|id| format!("视频 #{id} 之后"))
            .unwrap_or_else(|| "成片开头".to_string());
        let video = self
            .create_video_record(a4n_domain::media::CreateGeneratedVideoRecordDraftInput {
                project_id,
                chapter_id: Some(chapter_id),
                video_type: a4n_domain::video_workflow::VIDEO_TYPE_ASSEMBLY_INSERT.to_string(),
                workflow_mode: Some(prepared.workflow_mode),
                prompt: format!("成片衔接片段，插入位置：{anchor_label}。"),
                negative_prompt: None,
                model: EXTERNAL_IMPORT_MODEL.to_string(),
                width: facts.properties.width,
                height: facts.properties.height,
                duration_secs: facts.properties.duration_secs,
                fps: facts.properties.fps,
                source_video_id: None,
                source_image_id: None,
                provider_job_id: None,
                metadata_json: Some(prepared.metadata),
            })
            .await?;
        Ok(video_import_record_summary(&video, None))
    }
}

#[async_trait]
impl CanvasVideoImportApplicationPort for crate::OrchestratorContext {
    async fn create_imported_canvas_video_record(
        &self,
        project_id: i64,
        facts: ImportedVideoRecordFacts<'_>,
    ) -> Result<VideoImportRecordSummary, AppError> {
        let video = self
            .create_imported_canvas_video_record_validated(project_id, facts)
            .await?;
        Ok(video_import_record_summary(&video, None))
    }
}
