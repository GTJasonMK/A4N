//! Host 成图和改编使用的漫画记录访问。

use a4n_db::{DbHandle, manga::MangaPromptUpdatedAt};
use a4n_domain::manga::{
    MangaPagePromptRecord, MangaPipelineArtifactRecord, MangaPipelineArtifactStage,
};
use a4n_error::AppError;
use std::collections::HashMap;

use super::OrchestratorContext;
use crate::manga::manga_prompt_record_error;

/// Manga 领域 application owner。
#[derive(Clone)]
pub(super) struct MangaApplication {
    database: DbHandle,
}

impl MangaApplication {
    pub(super) fn new(database: DbHandle) -> Self {
        Self { database }
    }

    async fn manga_page_prompt_for_image_generation(
        &self,
        project_id: i64,
        chapter_id: i64,
        page_number: i32,
    ) -> Result<Option<MangaPagePromptRecord>, AppError> {
        a4n_db::manga::manga_page_prompt_for_image_generation(
            self.database.executor(),
            project_id,
            chapter_id,
            page_number,
        )
        .await
        .map_err(manga_prompt_record_error)
    }

    async fn mark_manga_page_prompt_image_completed_with_image(
        &self,
        page_prompt_id: i64,
        image_id: i64,
        expected_prompt_updated_at: MangaPromptUpdatedAt,
        updated_at: MangaPromptUpdatedAt,
    ) -> Result<(), AppError> {
        a4n_db::manga::mark_manga_page_prompt_image_completed_with_image(
            self.database.executor(),
            page_prompt_id,
            image_id,
            expected_prompt_updated_at,
            updated_at,
        )
        .await
        .map_err(manga_prompt_record_error)
    }

    async fn manga_page_prompt_by_id(
        &self,
        prompt_id: i64,
    ) -> Result<Option<MangaPagePromptRecord>, AppError> {
        a4n_db::manga::manga_page_prompt_by_id(self.database.executor(), prompt_id)
            .await
            .map_err(manga_prompt_record_error)
    }

    async fn manga_pipeline_artifacts_by_chapter(
        &self,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<Vec<MangaPipelineArtifactRecord>, AppError> {
        a4n_db::manga::manga_pipeline_artifacts_by_chapter(
            self.database.executor(),
            project_id,
            chapter_id,
        )
        .await
        .map_err(manga_prompt_record_error)
    }

    async fn manga_pipeline_artifacts_by_chapters(
        &self,
        project_id: i64,
        chapter_ids: &[i64],
        stage: MangaPipelineArtifactStage,
    ) -> Result<HashMap<i64, MangaPipelineArtifactRecord>, AppError> {
        a4n_db::manga::manga_pipeline_artifacts_by_chapters(
            self.database.executor(),
            project_id,
            chapter_ids,
            stage,
        )
        .await
        .map_err(manga_prompt_record_error)
    }

    async fn manga_pipeline_artifact(
        &self,
        project_id: i64,
        chapter_id: i64,
        stage: MangaPipelineArtifactStage,
        page_number: Option<u32>,
    ) -> Result<Option<MangaPipelineArtifactRecord>, AppError> {
        a4n_db::manga::manga_pipeline_artifact(
            self.database.executor(),
            project_id,
            chapter_id,
            stage,
            page_number,
        )
        .await
        .map_err(manga_prompt_record_error)
    }
}

impl OrchestratorContext {
    pub(crate) async fn manga_page_prompt_for_image_generation(
        &self,
        project_id: i64,
        chapter_id: i64,
        page_number: i32,
    ) -> Result<Option<MangaPagePromptRecord>, AppError> {
        self.manga
            .manga_page_prompt_for_image_generation(project_id, chapter_id, page_number)
            .await
    }

    pub(crate) async fn mark_manga_page_prompt_image_completed_with_image(
        &self,
        page_prompt_id: i64,
        image_id: i64,
        expected_prompt_updated_at: MangaPromptUpdatedAt,
        updated_at: MangaPromptUpdatedAt,
    ) -> Result<(), AppError> {
        self.manga
            .mark_manga_page_prompt_image_completed_with_image(
                page_prompt_id,
                image_id,
                expected_prompt_updated_at,
                updated_at,
            )
            .await
    }

    pub(crate) async fn manga_page_prompt_by_id(
        &self,
        prompt_id: i64,
    ) -> Result<Option<MangaPagePromptRecord>, AppError> {
        self.manga.manga_page_prompt_by_id(prompt_id).await
    }

    pub(crate) async fn manga_pipeline_artifacts_by_chapter(
        &self,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<Vec<MangaPipelineArtifactRecord>, AppError> {
        self.manga
            .manga_pipeline_artifacts_by_chapter(project_id, chapter_id)
            .await
    }

    pub(crate) async fn manga_pipeline_artifacts_by_chapters(
        &self,
        project_id: i64,
        chapter_ids: &[i64],
        stage: MangaPipelineArtifactStage,
    ) -> Result<HashMap<i64, MangaPipelineArtifactRecord>, AppError> {
        self.manga
            .manga_pipeline_artifacts_by_chapters(project_id, chapter_ids, stage)
            .await
    }

    pub(crate) async fn manga_pipeline_artifact(
        &self,
        project_id: i64,
        chapter_id: i64,
        stage: MangaPipelineArtifactStage,
        page_number: Option<u32>,
    ) -> Result<Option<MangaPipelineArtifactRecord>, AppError> {
        self.manga
            .manga_pipeline_artifact(project_id, chapter_id, stage, page_number)
            .await
    }
}
