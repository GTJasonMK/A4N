use a4n_db_models::models::{chapter::chapter, project::source_snapshot_chapter};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter};

use super::{
    VideoDbError, VideoProjectIdentity, validate_positive_video_i64, video_project_record,
};

pub async fn project_and_chapter_for_video_source<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    chapter_id: i64,
) -> Result<(VideoProjectIdentity, chapter::Model), VideoDbError> {
    validate_positive_video_i64(project_id, "project_id")?;
    validate_positive_video_i64(chapter_id, "chapter_id")?;
    let (project_result, chapter_result) =
        futures::join!(video_project_record(db, project_id), async {
            let chapter = chapter::Entity::find_by_id(chapter_id)
                .one(db)
                .await
                .map_err(VideoDbError::Database)?;
            chapter.ok_or_else(|| {
                VideoDbError::NotFound(format!("章节不存在: chapter_id={chapter_id}"))
            })
        },);
    let project = project_result?;
    let chapter = chapter_result?;
    Ok((project, chapter))
}

pub async fn project_and_chapter_for_video_source_records<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    chapter_id: i64,
) -> Result<(VideoProjectIdentity, a4n_domain::chapter::ChapterRecord), VideoDbError> {
    project_and_chapter_for_video_source(db, project_id, chapter_id)
        .await
        .map(|(project, chapter)| (project, crate::project::chapter_record(chapter)))
}

pub async fn chapter_video_source<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    chapter_id: i64,
    operation: &str,
    writable: bool,
) -> Result<a4n_domain::chapter::ChapterRecord, VideoDbError> {
    let (project, mut chapter) =
        project_and_chapter_for_video_source_records(db, project_id, chapter_id).await?;
    match project.project_kind.as_str() {
        "text" => {
            if chapter.project_id != project.id {
                return Err(VideoDbError::InvalidArgument(format!(
                    "{operation}失败：章节不属于文本项目 {project_id}"
                )));
            }
            if chapter.status == "deleted" || (writable && chapter.status == "generating") {
                return Err(VideoDbError::InvalidState {
                    current: chapter.status,
                    operation: operation.to_string(),
                });
            }
        }
        "video" => {
            if project.root_project_id != Some(chapter.project_id) {
                return Err(VideoDbError::InvalidArgument(format!(
                    "{operation}失败：章节不属于视频项目 {project_id} 绑定的根文本项目"
                )));
            }
            let snapshot_id =
                project
                    .source_snapshot_id
                    .ok_or_else(|| VideoDbError::InvalidState {
                        current: "missing_source_snapshot".to_string(),
                        operation: operation.to_string(),
                    })?;
            let snapshot = source_snapshot_chapter_for_video_source(db, snapshot_id, chapter_id)
                .await?
                .ok_or_else(|| {
                    VideoDbError::NotFound(format!(
                        "{operation}失败：视频项目 {project_id} 的源快照不包含章节 {chapter_id}"
                    ))
                })?;
            chapter.title = snapshot.title.or(chapter.title);
            chapter.content = snapshot.content;
            chapter.summary = snapshot.summary;
            chapter.analysis_data = snapshot.analysis_data_json;
            chapter.status = "completed".to_string();
        }
        other => {
            return Err(VideoDbError::InvalidArgument(format!(
                "{operation}失败：视频链路不支持项目类型 {other}: project_id={project_id}"
            )));
        }
    }
    Ok(chapter)
}

pub async fn source_snapshot_chapter_for_video_source<C: ConnectionTrait>(
    db: &C,
    snapshot_id: i64,
    chapter_id: i64,
) -> Result<Option<source_snapshot_chapter::Model>, VideoDbError> {
    validate_positive_video_i64(snapshot_id, "snapshot_id")?;
    validate_positive_video_i64(chapter_id, "chapter_id")?;
    source_snapshot_chapter::Entity::find()
        .filter(source_snapshot_chapter::Column::SnapshotId.eq(snapshot_id))
        .filter(source_snapshot_chapter::Column::SourceChapterId.eq(chapter_id))
        .one(db)
        .await
        .map_err(VideoDbError::Database)
}
