use a4n_api_contract::manga::{MangaPagePromptSourceSummary, MangaPipelineRunInput};
use a4n_db::{manga, project};
use a4n_domain::manga::{MangaPagePromptRecord, MangaPreprocessingV3};
use a4n_domain::source_spans::source_spans_for_content;
use a4n_error::AppError;

use crate::manga::{
    reference_assets::manga_reference_assets_json, require_adopted_manga_adaptation,
    resolve_manga_source_error, validate_manga_page_scope, validate_manga_run_scope,
};
use crate::pipeline_session::callback_app_error;
use crate::{WorkerState, pipeline_session::MangaHost};

use super::super::super::prompt::manga_preprocessing_summary;
use super::super::completion::complete_pipeline;
use super::super::contracts::MangaRunContext;
use super::super::page_slots::run_page_slots;
use super::super::preprocessing::{MangaPreprocessingInput, run_manga_preprocessing};
use a4n_domain::source_markers::SourceMarkerMap;

impl WorkerState {
    pub(crate) async fn run_pipeline(
        &self,
        user_id: i64,
        input: MangaPipelineRunInput,
        host: &MangaHost,
    ) -> Result<Vec<(i64, i32, Option<i64>)>, AppError> {
        let rows = self.generate_page_prompts(user_id, input, host).await?;
        Ok(rows
            .into_iter()
            .map(|row| (row.id, row.page_number, row.generated_image_id))
            .collect())
    }

    async fn generate_page_prompts(
        &self,
        user_id: i64,
        input: MangaPipelineRunInput,
        host: &MangaHost,
    ) -> Result<Vec<MangaPagePromptRecord>, AppError> {
        let MangaPipelineRunInput {
            chapter_id,
            chapter_number,
            page_number,
            project_id,
            task_id,
            workflow_run_id,
            resume_from_checkpoint,
            stop_after,
            run_stage,
            image_size,
        } = input;
        validate_manga_page_scope(page_number, stop_after)?;
        validate_manga_run_scope(run_stage, stop_after, page_number)?;
        let writable = self
            .writable_source(user_id, project_id, chapter_id, "启动漫画流水线")
            .await
            .map_err(|error| callback_app_error(error.into()))?;
        let db = self.database.executor();
        let source = project::resolve_chapter_source(db, project_id, chapter_id)
            .await
            .map_err(resolve_manga_source_error)?;
        if source.source_chapter_id != chapter_id || source.chapter_number != chapter_number {
            return Err(AppError::InvalidArgument("漫画章节与任务来源不一致".into()));
        }
        let character_portraits = project::manga_character_portrait_refs(db, project_id).await?;
        let available_reference_images =
            manga::manga_reference_candidate_images(db, project_id, chapter_id).await?;
        let input_fingerprint = a4n_manga_core::manga_pipeline_run_fingerprint(
            &writable.content,
            &character_portraits,
            &available_reference_images,
            run_stage,
        );
        let tx = self.database.begin().await?;
        let stored_fingerprint = manga::lock_generated_manga_artifact_write(
            &tx,
            project_id,
            chapter_id,
            workflow_run_id,
            &task_id,
        )
        .await?;
        if stored_fingerprint.as_ref() != Some(&input_fingerprint)
            || source.content_sha256 != a4n_domain::source_text_hash(&writable.content)
        {
            return Err(AppError::InvalidState {
                current: "manga_pipeline_source_changed".into(),
                operation: "启动漫画流水线，请刷新后重试".into(),
            });
        }
        tx.commit().await?;
        let reference_assets = manga_reference_assets_json(&character_portraits);
        if run_stage == Some(a4n_domain::manga::MangaPipelineArtifactStage::Preprocessing) {
            run_manga_preprocessing(
                self,
                MangaPreprocessingInput {
                    project_id,
                    user_id,
                    chapter_id,
                    chapter_number,
                    chapter_content: &source.content,
                    host,
                    reference_assets,
                    task_id: &task_id,
                    workflow_run_id,
                    resume_from_checkpoint,
                },
            )
            .await?;
            return Ok(manga::manga_page_prompts_by_chapter(db, project_id, chapter_id).await?);
        }
        let preprocessing_input_fingerprint =
            a4n_domain::manga::manga_preprocessing_input_fingerprint(
                &source.content_sha256,
                source.chapter_number,
                &reference_assets,
            );
        let preprocessing = manga::manga_pipeline_artifact(
            db,
            project_id,
            chapter_id,
            a4n_domain::manga::MangaPipelineArtifactStage::Preprocessing,
            None,
        )
        .await?
        .ok_or_else(|| AppError::InvalidState {
            current: "manga_preprocessing_missing".into(),
            operation: "请先完成漫画预处理".into(),
        })?;
        if preprocessing.stale || preprocessing.input_fingerprint != preprocessing_input_fingerprint
        {
            return Err(AppError::InvalidState {
                current: "manga_preprocessing_stale".into(),
                operation: "原文章节已变化，请重新运行漫画预处理".into(),
            });
        }
        let preprocessing_fingerprint = preprocessing.output_fingerprint.clone();
        let preprocessing: MangaPreprocessingV3 = serde_json::from_value(preprocessing.payload)
            .map_err(|error| AppError::InvalidArgument(format!("漫画预处理产物无效: {error}")))?;
        preprocessing
            .validate()
            .map_err(AppError::InvalidArgument)?;
        let adaptation =
            require_adopted_manga_adaptation(db, &source, &preprocessing_fingerprint).await?;
        let chapter_content = source.content.clone();
        let source_spans =
            source_spans_for_content(chapter_id, source.chapter_number, &chapter_content);
        let source_markers = SourceMarkerMap::from_source_spans(&source_spans)?;
        let source_metadata = MangaPagePromptSourceSummary {
            root_project_id: source.root_project_id,
            source_chapter_id: source.source_chapter_id,
            source_snapshot_id: source.source_snapshot_id,
            source_snapshot_chapter_id: source.source_snapshot_chapter_id,
            source_revision_key: source.source_revision_key.clone(),
            content_sha256: source.content_sha256.clone(),
            adaptation_plan_id: adaptation.record.id,
            adaptation_plan_revision: adaptation.record.revision,
            adaptation_plan_sha256: adaptation.record.sha256.clone(),
        };
        let prompt_fingerprint = serde_json::json!({
            "pipeline_contract": "manga_page_pipeline_v2",
            "prompts": host.prompt_fingerprint().await?,
        });
        let mut context = MangaRunContext {
            service: self,
            chapter_id,
            chapter_number,
            page_number,
            project_id,
            user_id,
            adaptation,
            host,
            task_id: &task_id,
            workflow_run_id,
            resume_from_checkpoint,
            stop_after,
            run_stage,
            image_size,
            chapter_content,
            source_spans,
            source_markers,
            reference_assets,
            source_metadata,
            available_reference_images,
            prompt_fingerprint,
        };
        let extraction_summary = manga_preprocessing_summary(&preprocessing)?;
        if let Some(stage) = run_stage {
            return super::super::single_stage::run_single_stage(
                &mut context,
                stage,
                &extraction_summary,
            )
            .await;
        }
        let (page_slots, new_input_fingerprint) =
            run_page_slots(&context, &extraction_summary).await?;
        complete_pipeline(
            &context,
            &extraction_summary,
            page_slots,
            new_input_fingerprint,
        )
        .await
    }
}
