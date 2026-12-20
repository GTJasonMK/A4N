use a4n_db_models::models::chapter::manga_pipeline_artifact::{self, Column as ArtifactColumn};
use a4n_domain::manga::{MangaPipelineArtifactRecord, MangaPipelineArtifactStage};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter};
use std::collections::HashMap;

use super::{MangaPromptRecordError, manga_record_database, require_positive_manga_id};

/// Read chapter-level artifacts for several chapters with one database round trip.
pub async fn manga_pipeline_artifacts_by_chapters(
    db: &impl crate::DbExecutor,
    project_id: i64,
    chapter_ids: &[i64],
    stage: MangaPipelineArtifactStage,
) -> Result<HashMap<i64, MangaPipelineArtifactRecord>, MangaPromptRecordError> {
    require_positive_manga_id(project_id, "project_id")?;
    for chapter_id in chapter_ids {
        require_positive_manga_id(*chapter_id, "chapter_id")?;
    }
    if chapter_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let page_number = artifact_scope(stage, None)?;
    manga_pipeline_artifact::Entity::find()
        .filter(ArtifactColumn::ProjectId.eq(project_id))
        .filter(ArtifactColumn::ChapterId.is_in(chapter_ids.to_vec()))
        .filter(ArtifactColumn::Stage.eq(stage.key()))
        .filter(ArtifactColumn::PageNumber.eq(page_number))
        .all(db)
        .await
        .map_err(manga_record_database("批量读取漫画阶段产物失败"))?
        .into_iter()
        .map(|model| {
            manga_pipeline_artifact_record(model).map(|record| (record.chapter_id, record))
        })
        .collect()
}

pub async fn manga_pipeline_artifact(
    db: &impl crate::DbExecutor,
    project_id: i64,
    chapter_id: i64,
    stage: MangaPipelineArtifactStage,
    page_number: Option<u32>,
) -> Result<Option<MangaPipelineArtifactRecord>, MangaPromptRecordError> {
    require_positive_manga_id(project_id, "project_id")?;
    require_positive_manga_id(chapter_id, "chapter_id")?;
    let page_number = artifact_scope(stage, page_number)?;
    artifact_by_scope(db, project_id, chapter_id, stage, page_number)
        .await?
        .map(manga_pipeline_artifact_record)
        .transpose()
}

pub(super) async fn artifact_by_scope<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    chapter_id: i64,
    stage: MangaPipelineArtifactStage,
    page_number: i32,
) -> Result<Option<manga_pipeline_artifact::Model>, MangaPromptRecordError> {
    manga_pipeline_artifact::Entity::find()
        .filter(ArtifactColumn::ProjectId.eq(project_id))
        .filter(ArtifactColumn::ChapterId.eq(chapter_id))
        .filter(ArtifactColumn::Stage.eq(stage.key()))
        .filter(ArtifactColumn::PageNumber.eq(page_number))
        .one(db)
        .await
        .map_err(manga_record_database("读取漫画阶段产物失败"))
}

pub(super) fn artifact_scope(
    stage: MangaPipelineArtifactStage,
    page_number: Option<u32>,
) -> Result<i32, MangaPromptRecordError> {
    match (stage.page_scoped(), page_number) {
        (true, Some(page_number)) if page_number > 0 => i32::try_from(page_number)
            .map_err(|_| MangaPromptRecordError::InvalidArgument("漫画页码超出范围".into())),
        (false, None) => Ok(0),
        (true, _) => Err(MangaPromptRecordError::InvalidArgument(
            "页级阶段必须提供正整数页码".into(),
        )),
        (false, Some(_)) => Err(MangaPromptRecordError::InvalidArgument(
            "章节级阶段不能指定页码".into(),
        )),
    }
}

pub(super) fn manga_pipeline_artifact_record(
    record: manga_pipeline_artifact::Model,
) -> Result<MangaPipelineArtifactRecord, MangaPromptRecordError> {
    let (stage, page_number) = manga_pipeline_artifact_scope(&record.stage, record.page_number)?;
    Ok(MangaPipelineArtifactRecord {
        id: record.id,
        project_id: record.project_id,
        chapter_id: record.chapter_id,
        stage,
        page_number,
        input_fingerprint: record.input_fingerprint,
        output_fingerprint: record.output_fingerprint,
        payload: record.payload,
        stale: record.stale,
        created_at: record.created_at.to_string(),
        updated_at: record.updated_at.to_string(),
    })
}

pub(super) fn manga_pipeline_artifact_scope(
    stage: &str,
    page_number: i32,
) -> Result<(MangaPipelineArtifactStage, Option<u32>), MangaPromptRecordError> {
    let stage = MangaPipelineArtifactStage::from_key(stage).ok_or_else(|| {
        MangaPromptRecordError::InvalidArgument(format!("数据库中的漫画阶段无效：{stage}"))
    })?;
    let page_number = if page_number == 0 {
        None
    } else {
        Some(u32::try_from(page_number).map_err(|_| {
            MangaPromptRecordError::InvalidArgument("数据库中的漫画页码无效".into())
        })?)
    };
    Ok((stage, page_number))
}
