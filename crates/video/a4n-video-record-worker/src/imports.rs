use a4n_api_contract::video::VideoImportRecordSummary;
use a4n_domain::{
    EXTERNAL_IMPORT_MODEL,
    media::CreateGeneratedVideoRecordDraftInput,
    source_spans::metadata_source_content_sha256,
    video_prompt::{self as chapter_video_prompt, ChapterVideoPromptSummary},
};
use a4n_error::AppError;
use a4n_video_record_worker_contract::{
    CreateImportedAssemblyInsertVideoInput, CreateImportedChapterVideoInput,
    VIDEO_RECORD_IMPORT_ASSEMBLY_INSERT_OPERATION, VIDEO_RECORD_IMPORT_CHAPTER_OPERATION,
};
use a4n_worker_contract::{WorkerEnvelope, WorkerFailure};

use crate::{WorkerState, validate_request};

impl WorkerState {
    pub(super) async fn create_imported_assembly_insert_video_record(
        &self,
        request: WorkerEnvelope<CreateImportedAssemblyInsertVideoInput<'static>>,
    ) -> Result<VideoImportRecordSummary, a4n_worker_contract::WorkerFailure> {
        validate_request(&request, VIDEO_RECORD_IMPORT_ASSEMBLY_INSERT_OPERATION)?;
        crate::validate_required_project_scope(&request, request.payload.project_id)?;
        let user_id = request.principal.require_user_id()?;
        let input = request.payload;
        WorkerFailure::require_positive_id(input.project_id, "project_id")?;
        WorkerFailure::require_positive_id(input.chapter_id, "chapter_id")?;
        if input.workflow_mode.trim().is_empty() {
            return Err(WorkerFailure::invalid_request("workflow_mode 不能为空"));
        }

        let metadata = serde_json::json!({
            "assembly_insert": {
                "source_file_name": input.source_file_name,
                "source_extension": input.source_extension,
                "imported_at": input.imported_at,
            }
        });
        let application = crate::VideoRecordApplication::new(self.database.clone());
        let (workflow_mode, metadata) = application
            .prepare_assembly_insert_position(
                user_id,
                input.project_id,
                input.chapter_id,
                input.workflow_mode.as_ref(),
                input.insert_after_video_id,
                metadata,
            )
            .await
            .map_err(a4n_worker_db_adapter::map_app_error)?;
        let anchor_label = input
            .insert_after_video_id
            .map(|id| format!("视频 #{id} 之后"))
            .unwrap_or_else(|| "成片开头".to_string());
        let video = a4n_db::video::read_models::create_generated_video_record(
            self.database.executor(),
            CreateGeneratedVideoRecordDraftInput {
                project_id: input.project_id,
                chapter_id: Some(input.chapter_id),
                video_type: a4n_domain::video_workflow::VIDEO_TYPE_ASSEMBLY_INSERT.to_string(),
                workflow_mode: Some(workflow_mode),
                prompt: format!("成片衔接片段，插入位置：{anchor_label}。"),
                negative_prompt: None,
                model: EXTERNAL_IMPORT_MODEL.to_string(),
                width: input.properties.width,
                height: input.properties.height,
                duration_secs: input.properties.duration_secs,
                fps: input.properties.fps,
                source_video_id: None,
                source_image_id: None,
                provider_job_id: None,
                metadata_json: Some(metadata),
            },
        )
        .await
        .map_err(|error| a4n_worker_db_adapter::map_app_error(AppError::from(error)))?;
        Ok(VideoImportRecordSummary {
            id: video.id,
            project_id: video.project_id,
            chapter_id: video.chapter_id,
            video_type: video.video_type,
            workflow_mode: video.workflow_mode,
            prompt_id: None,
        })
    }

    pub(super) async fn create_imported_chapter_video_record(
        &self,
        request: WorkerEnvelope<CreateImportedChapterVideoInput<'static>>,
    ) -> Result<VideoImportRecordSummary, a4n_worker_contract::WorkerFailure> {
        validate_request(&request, VIDEO_RECORD_IMPORT_CHAPTER_OPERATION)?;
        crate::validate_required_project_scope(&request, request.payload.project_id)?;
        let user_id = request.principal.require_user_id()?;
        let input = request.payload;
        WorkerFailure::require_positive_id(input.project_id, "project_id")?;
        WorkerFailure::require_positive_id(input.chapter_id, "chapter_id")?;
        WorkerFailure::require_positive_id(input.prompt_id, "prompt_id")?;

        let application = crate::VideoRecordApplication::new(self.database.clone());
        let prompt = application
            .prepare_imported_chapter_video_prompt(
                user_id,
                input.project_id,
                input.chapter_id,
                input.prompt_id,
            )
            .await
            .map_err(a4n_worker_db_adapter::map_app_error)?;
        let prompt_text = imported_prompt_text(&prompt);
        let metadata = a4n_video::imported_chapter_video_metadata(
            prompt.id,
            prompt.shot_number,
            &prompt.prompt_type,
            &input.source_file_name,
            &input.source_extension,
            &input.imported_at,
            prompt.metadata_json.as_ref(),
        );
        let video = a4n_db::video::read_models::create_generated_video_record(
            self.database.executor(),
            CreateGeneratedVideoRecordDraftInput {
                project_id: input.project_id,
                chapter_id: Some(input.chapter_id),
                video_type: a4n_domain::video_workflow::VIDEO_TYPE_CHAPTER.to_string(),
                workflow_mode: Some(prompt.workflow_mode.clone()),
                prompt: prompt_text,
                negative_prompt: prompt.negative_prompt,
                model: EXTERNAL_IMPORT_MODEL.to_string(),
                width: input.properties.width,
                height: input.properties.height,
                duration_secs: input.properties.duration_secs,
                fps: input.properties.fps,
                source_video_id: None,
                source_image_id: None,
                provider_job_id: None,
                metadata_json: Some(metadata),
            },
        )
        .await
        .map_err(|error| a4n_worker_db_adapter::map_app_error(AppError::from(error)))?;
        Ok(VideoImportRecordSummary {
            id: video.id,
            project_id: video.project_id,
            chapter_id: video.chapter_id,
            video_type: video.video_type,
            workflow_mode: video.workflow_mode,
            prompt_id: Some(prompt.id),
        })
    }
}

impl crate::VideoRecordApplication {
    async fn prepare_imported_chapter_video_prompt(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
        prompt_id: i64,
    ) -> Result<ChapterVideoPromptSummary, AppError> {
        self.verify_editor(project_id, user_id).await?;
        let source = self
            .chapter_source(project_id, chapter_id, "导入视频", true)
            .await?;
        let source_content_sha256 = a4n_domain::source_text_hash(&source.content);
        let prompt = a4n_db::video::read_models::chapter_video_prompt_by_id(
            self.database.executor(),
            prompt_id,
        )
        .await?
        .ok_or_else(|| AppError::NotFound(format!("视频提示词不存在: {prompt_id}")))?;
        if prompt.project_id != project_id {
            return Err(AppError::InvalidArgument(format!(
                "视频提示词 #{} 不属于当前项目 {}",
                prompt.id, project_id
            )));
        }
        if prompt.chapter_id != chapter_id {
            return Err(AppError::InvalidArgument(format!(
                "视频提示词 #{} 不属于当前章节 {}",
                prompt.id, chapter_id
            )));
        }
        if prompt.prompt_type != chapter_video_prompt::PROMPT_TYPE_VIDEO {
            return Err(AppError::InvalidArgument(
                "请选择 video_prompt 类型的提示词导入视频".into(),
            ));
        }
        if prompt.status == chapter_video_prompt::STATUS_RUNNING {
            return Err(AppError::InvalidArgument(format!(
                "视频提示词 #{} 正在运行，不能导入视频",
                prompt.id
            )));
        }
        if let Some(prompt_source_hash) =
            metadata_source_content_sha256(prompt.metadata_json.as_ref())
            && prompt_source_hash != source_content_sha256
        {
            return Err(AppError::InvalidArgument(
                "当前提示词基于旧正文内容，请重新生成视频提示词".into(),
            ));
        }
        Ok(ChapterVideoPromptSummary::from(&prompt))
    }
}

fn imported_prompt_text(prompt: &a4n_domain::video_prompt::ChapterVideoPromptSummary) -> String {
    let mut sections = vec![prompt.visual_prompt.trim().to_string()];
    if let Some(motion) = prompt
        .motion_prompt
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        sections.push(format!("Motion Prompt:\n{motion}"));
    }
    sections.join("\n\n")
}
