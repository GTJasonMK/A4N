//! Host 成图和改编使用的漫画记录访问。

use a4n_db::DbHandle;
use a4n_domain::manga::{MangaPipelineArtifactRecord, MangaPipelineArtifactStage};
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
