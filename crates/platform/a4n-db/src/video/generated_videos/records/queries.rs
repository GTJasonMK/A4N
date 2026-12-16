use a4n_db_models::models::ai::generated_video;
use a4n_domain::video_workflow::assembly_push::{
    ASSEMBLY_PUSH_RECORD_STATUSES, is_active_assembly_push_status, parse_assembly_push_metadata,
};
use a4n_domain::video_workflow::{VIDEO_TYPE_ASSEMBLY_PUSH, is_assembly_clip_video_type};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
};
use serde_json::Value;

use crate::video::VideoDbError;

pub async fn generated_video_is_pushed_source<C: ConnectionTrait>(
    db: &C,
    video: &generated_video::Model,
) -> Result<bool, VideoDbError> {
    if !is_assembly_clip_video_type(&video.video_type) {
        return Ok(false);
    }
    let (Some(chapter_id), Some(workflow_mode)) = (
        video.chapter_id,
        video.workflow_mode.as_deref().map(str::trim),
    ) else {
        return Ok(false);
    };
    let rows = generated_video::Entity::find()
        .filter(generated_video::Column::ProjectId.eq(video.project_id))
        .filter(generated_video::Column::ChapterId.eq(chapter_id))
        .filter(generated_video::Column::WorkflowMode.eq(workflow_mode))
        .filter(generated_video::Column::VideoType.eq(VIDEO_TYPE_ASSEMBLY_PUSH))
        .filter(generated_video::Column::Status.is_in(ASSEMBLY_PUSH_RECORD_STATUSES))
        .select_only()
        .column(generated_video::Column::Id)
        .column(generated_video::Column::MetadataJson)
        .into_tuple::<(i64, Option<Value>)>()
        .all(db)
        .await?;
    for (id, metadata) in rows {
        let push = parse_assembly_push_metadata(id, metadata.as_ref())
            .map_err(VideoDbError::InvalidArgument)?;
        if is_active_assembly_push_status(&push.status) && push.source_video_ids.contains(&video.id)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub async fn generated_video_by_id<C>(
    db: &C,
    video_id: i64,
) -> Result<Option<generated_video::Model>, DbErr>
where
    C: ConnectionTrait,
{
    generated_video::Entity::find_by_id(video_id).one(db).await
}

pub async fn generated_videos_by_ids<C: ConnectionTrait>(
    db: &C,
    video_ids: &[i64],
) -> Result<Vec<generated_video::Model>, DbErr> {
    if video_ids.is_empty() {
        return Ok(Vec::new());
    }
    generated_video::Entity::find()
        .filter(generated_video::Column::Id.is_in(video_ids.iter().copied()))
        .all(db)
        .await
}

pub async fn generated_videos_for_chapter<C>(
    db: &C,
    project_id: i64,
    chapter_id: i64,
) -> Result<Vec<generated_video::Model>, DbErr>
where
    C: ConnectionTrait,
{
    generated_video::Entity::find()
        .filter(generated_video::Column::ProjectId.eq(project_id))
        .filter(generated_video::Column::ChapterId.eq(chapter_id))
        .order_by_desc(generated_video::Column::CreatedAt)
        .all(db)
        .await
}

pub async fn generated_videos_by_provider_job_id<C>(
    db: &C,
    project_id: Option<i64>,
    provider_job_id: &str,
) -> Result<Vec<generated_video::Model>, DbErr>
where
    C: ConnectionTrait,
{
    let provider_job_id = provider_job_id.trim();
    if provider_job_id.is_empty() {
        return Err(DbErr::Custom("provider_job_id 不能为空".to_string()));
    }
    if project_id.is_some_and(|value| value <= 0) {
        return Err(DbErr::Custom(
            "provider job project_id 必须为正整数".to_string(),
        ));
    }
    let mut query = generated_video::Entity::find()
        .filter(generated_video::Column::ProviderJobId.eq(provider_job_id))
        .order_by_asc(generated_video::Column::Id)
        .limit(2);
    if let Some(project_id) = project_id {
        query = query.filter(generated_video::Column::ProjectId.eq(project_id));
    }
    query.all(db).await
}
