use a4n_domain::{
    chapter::ResolvedChapterSource,
    manga::{
        MangaPageAdaptationV1, MangaPageContentV1, MangaPipelineArtifactStage,
        manga_preprocessing_input_fingerprint, manga_reference_assets_json,
        page_contracts::{parse_manga_page_adaptation, parse_manga_page_storyboard},
    },
    media_authoring::{AdaptationTarget, PreparedAdaptation, require_manga_adaptation},
    source_spans::{SourceSpan, source_spans_for_content},
};
use a4n_error::AppError;
use serde_json::Value;

use super::manga_pipeline_artifact;
use crate::project::{ProjectFamilyDbError, ResolveChapterSourceError};

pub async fn manga_reference_candidate_images(
    db: &impl crate::DbExecutor,
    project_id: i64,
    chapter_id: i64,
) -> Result<Vec<a4n_domain::media::GeneratedImageRecord>, AppError> {
    let (project_id, root_project_id) =
        crate::project::project_or_derived_family_access_ids(db, project_id).await?;
    let project_ids = std::iter::once(project_id)
        .chain(root_project_id)
        .collect::<Vec<_>>();
    Ok(
        crate::video::read_models::video_reference_candidate_image_records(
            db,
            &project_ids,
            chapter_id,
        )
        .await?,
    )
}

pub async fn current_manga_preprocessing_input_fingerprint(
    db: &impl crate::DbExecutor,
    project_id: i64,
    content_sha256: &str,
    chapter_number: i32,
) -> Result<String, ProjectFamilyDbError> {
    let portraits = crate::project::manga_character_portrait_refs(db, project_id).await?;
    Ok(manga_preprocessing_input_fingerprint(
        content_sha256,
        chapter_number,
        &manga_reference_assets_json(&portraits),
    ))
}

pub async fn current_manga_page_source(
    db: &impl crate::DbExecutor,
    project_id: i64,
    chapter_id: i64,
) -> Result<(ResolvedChapterSource, PreparedAdaptation, Vec<SourceSpan>), AppError> {
    let source = crate::project::resolve_chapter_source(db, project_id, chapter_id)
        .await
        .map_err(|error| match error {
            ResolveChapterSourceError::InvalidArgument(message) => {
                AppError::InvalidArgument(message)
            }
            ResolveChapterSourceError::InvalidState(message) => AppError::InvalidState {
                current: message,
                operation: "解析漫画章节来源".into(),
            },
            ResolveChapterSourceError::NotFound(message) => AppError::NotFound(message),
            ResolveChapterSourceError::Database(error) => AppError::database(error),
        })?;
    let preprocessing = manga_pipeline_artifact(
        db,
        project_id,
        chapter_id,
        MangaPipelineArtifactStage::Preprocessing,
        None,
    )
    .await?
    .ok_or_else(|| AppError::InvalidState {
        current: "manga_preprocessing_missing".into(),
        operation: "请先完成漫画预处理".into(),
    })?;
    let input_fingerprint = current_manga_preprocessing_input_fingerprint(
        db,
        project_id,
        &a4n_domain::source_text_hash(&source.content),
        source.chapter_number,
    )
    .await?;
    if preprocessing.stale || preprocessing.input_fingerprint != input_fingerprint {
        return Err(AppError::InvalidState {
            current: "manga_preprocessing_stale".into(),
            operation: "请先重新运行漫画预处理".into(),
        });
    }
    let adaptation = require_manga_adaptation(
        crate::media_authoring::current_adaptation(db, &source, AdaptationTarget::Manga).await?,
        &preprocessing.output_fingerprint,
    )?;
    let spans = source_spans_for_content(
        source.source_chapter_id,
        source.chapter_number,
        &source.content,
    );
    Ok((source, adaptation, spans))
}

pub async fn required_page_stage_payload(
    db: &impl crate::DbExecutor,
    project_id: i64,
    chapter_id: i64,
    stage: MangaPipelineArtifactStage,
    page_number: u32,
) -> Result<Value, AppError> {
    let artifact = manga_pipeline_artifact(db, project_id, chapter_id, stage, Some(page_number))
        .await?
        .ok_or_else(|| AppError::InvalidState {
            current: format!("manga_stage_artifact_missing:{}:{page_number}", stage.key()),
            operation: format!("保存当前阶段前需要先完成 {}", stage.key()),
        })?;
    if artifact.stale {
        return Err(AppError::InvalidState {
            current: format!("manga_stage_artifact_stale:{}:{page_number}", stage.key()),
            operation: format!("请先重跑过期的前置阶段 {}", stage.key()),
        });
    }
    Ok(artifact.payload)
}

pub async fn validate_page_artifact_chain_to_storyboard(
    db: &impl crate::DbExecutor,
    project_id: i64,
    chapter_id: i64,
    page_number: u32,
) -> Result<(), AppError> {
    let stage_payload =
        |stage| required_page_stage_payload(db, project_id, chapter_id, stage, page_number);
    let content: MangaPageContentV1 =
        serde_json::from_value(stage_payload(MangaPipelineArtifactStage::PageContent).await?)?;
    let adaptation: MangaPageAdaptationV1 = parse_manga_page_adaptation(
        &stage_payload(MangaPipelineArtifactStage::PageAdaptation).await?,
        &content,
        "manga_page_adaptation_plan",
    )?;
    parse_manga_page_storyboard(
        &stage_payload(MangaPipelineArtifactStage::Storyboard).await?,
        page_number,
        &content,
        &adaptation,
        "manga_page_storyboard",
    )?;
    Ok(())
}
