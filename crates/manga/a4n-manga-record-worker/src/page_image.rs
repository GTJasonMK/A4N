use a4n_db::{DbExecutor, manga, project::ChapterMangaSourceSummary};
use a4n_domain::{
    collaboration::ProjectAccessRole,
    manga::{MangaPagePromptRecord, MangaPipelineArtifactStage},
    source_spans::{ChapterSourceContext, source_metadata},
};
use a4n_error::AppError;
use a4n_manga_record_worker_contract::{
    MANGA_PAGE_IMAGE_PREPARE_OPERATION, MANGA_PAGE_IMAGE_PUBLISH_OPERATION, MangaPageImageInput,
    MangaPageImagePlan, PublishMangaPageImageInput, WorkerEnvelope,
};
use a4n_worker_db_adapter::{
    map_app_error, map_collaboration_db_error, map_project_family_db_error,
};

use crate::{
    WorkerState,
    protocol::{WorkerFailure, manga_error, validate_request},
};

impl WorkerState {
    pub(super) async fn prepare_page_image(
        &self,
        request: WorkerEnvelope<MangaPageImageInput>,
    ) -> Result<MangaPageImagePlan, WorkerFailure> {
        validate_request(&request, MANGA_PAGE_IMAGE_PREPARE_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        let project_id = request.require_project_scope(request.payload.project_id)?;
        let MangaPageImageInput {
            chapter_number,
            page_number,
            allow_existing,
            ..
        } = request.payload;
        if chapter_number <= 0 || page_number <= 0 {
            return Err(WorkerFailure::invalid_request(
                "chapter_number 和 page_number 必须大于 0",
            ));
        }
        let db = self.database.executor();
        a4n_db::collaboration::verify_project_permission(
            db,
            project_id,
            user_id,
            ProjectAccessRole::Editor,
        )
        .await
        .map_err(map_collaboration_db_error)?;
        let source = page_image_source(db, project_id, chapter_number).await?;
        let page = manga::manga_page_prompt_for_image_generation(
            db,
            project_id,
            source.chapter_id,
            page_number,
        )
        .await
        .map_err(manga_error)?;
        if !allow_existing {
            let exists = if page
                .as_ref()
                .is_some_and(|page| page.generated_image_id.is_some())
            {
                Some("成图")
            } else if manga::manga_pipeline_artifact(
                db,
                project_id,
                source.chapter_id,
                MangaPipelineArtifactStage::Image,
                Some(page_number as u32),
            )
            .await
            .map_err(manga_error)?
            .is_some()
            {
                Some("成图产物")
            } else {
                None
            };
            if let Some(exists) = exists {
                return Err(WorkerFailure::conflict(format!(
                    "manga_page_image_exists: 第 {chapter_number} 章第 {page_number} 页已有{exists}，请先删除后再生成"
                )));
            }
        }
        let page = page.ok_or_else(|| {
            WorkerFailure::not_found(format!(
                "第 {chapter_number} 章第 {page_number} 页没有整页漫画提示词，请先运行漫画流水线"
            ))
        })?;
        page_image_plan(&page, &source).map_err(map_app_error)
    }

    pub(super) async fn publish_page_image(
        &self,
        request: WorkerEnvelope<PublishMangaPageImageInput>,
    ) -> Result<(), WorkerFailure> {
        validate_request(&request, MANGA_PAGE_IMAGE_PUBLISH_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        request.require_project_scope(request.payload.project_id)?;
        let input = request.payload;
        self.writable_source(
            user_id,
            input.project_id,
            input.chapter_id,
            "绑定漫画页生成图片",
        )
        .await?;
        manga::publish_manga_page_image(
            self.database.executor(),
            (input.project_id, input.chapter_id, input.page_number),
            input.page_prompt_id,
            input.image_id,
            input.expected_prompt_updated_at,
            chrono::Utc::now().naive_utc(),
        )
        .await
        .map_err(manga_error)
    }
}

pub(crate) async fn page_image_source(
    db: &impl DbExecutor,
    project_id: i64,
    chapter_number: i32,
) -> Result<ChapterMangaSourceSummary, WorkerFailure> {
    let source =
        a4n_db::project::chapter_manga_source_by_number(db, project_id, chapter_number, true)
            .await
            .map_err(map_project_family_db_error)?;
    a4n_manga_core::validate_manga_source_write(
        &source.status,
        source.chapter_number,
        "生成漫画页图片",
    )
    .map_err(WorkerFailure::invalid_request)?;
    if source.content.trim().is_empty() {
        return Err(WorkerFailure::invalid_request(
            "章节正文为空，无法生成漫画页图片",
        ));
    }
    Ok(source)
}

pub(crate) fn page_image_plan(
    page: &MangaPagePromptRecord,
    source: &ChapterMangaSourceSummary,
) -> Result<MangaPageImagePlan, AppError> {
    let layout = a4n_manga_core::manga_page_image_generation_layout(
        page.id,
        page.page_number,
        page.layout.as_ref(),
    )
    .map_err(AppError::InvalidArgument)?;
    let content = &source.content;
    if layout.source.content_sha256.trim().is_empty() {
        return Err(AppError::InvalidArgument(format!(
            "漫画提示词 #{} 缺少章节正文指纹，请重新生成漫画提示词",
            page.id
        )));
    }
    if page.chapter_id != source.chapter_id
        || layout.source.content_sha256 != a4n_domain::source_text_hash(content)
    {
        return Err(AppError::InvalidArgument(format!(
            "漫画提示词 #{} 基于旧章节正文，请重新生成漫画提示词",
            page.id
        )));
    }
    let prompt = page.image_prompt.trim();
    if prompt.is_empty() {
        return Err(AppError::InvalidArgument(format!(
            "第 {} 章第 {} 页整页漫画提示词为空，请先重新生成或补全提示词",
            source.chapter_number, page.page_number
        )));
    }
    Ok(MangaPageImagePlan {
        chapter_id: page.chapter_id,
        page_prompt_id: page.id,
        prompt_updated_at: page.updated_at,
        prompt: prompt.into(),
        reference_bindings: layout.reference_bindings,
        system_reference_images: layout
            .pipeline
            .reference_discovery
            .map_or_else(Vec::new, |discovery| discovery.references),
        source: source_metadata(ChapterSourceContext { content }),
    })
}
