use a4n_db_models::models::ai::video_gen_config;
use a4n_error::AppError;
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, Set,
};

use super::contracts::VideoConfigRecordInput;

pub async fn list_video_config_records<C>(db: &C) -> Result<Vec<video_gen_config::Model>, AppError>
where
    C: ConnectionTrait,
{
    video_gen_config::Entity::find()
        .order_by_asc(video_gen_config::Column::Name)
        .all(db)
        .await
        .map_err(AppError::from)
}

pub async fn video_config_by_id<C>(
    db: &C,
    config_id: i64,
) -> Result<video_gen_config::Model, AppError>
where
    C: ConnectionTrait,
{
    video_gen_config::Entity::find_by_id(config_id)
        .one(db)
        .await
        .map_err(AppError::from)?
        .ok_or_else(|| AppError::NotFound(format!("视频配置 #{config_id} 不存在")))
}

pub async fn create_video_config_record<C>(
    db: &C,
    input: VideoConfigRecordInput,
) -> Result<video_gen_config::Model, AppError>
where
    C: ConnectionTrait,
{
    ensure_video_config_name_available(db, input.access.owner_user_id, &input.name, None).await?;
    insert_video_config_record(db, input, false).await
}

pub(crate) async fn insert_video_config_record<C>(
    db: &C,
    input: VideoConfigRecordInput,
    is_default: bool,
) -> Result<video_gen_config::Model, AppError>
where
    C: ConnectionTrait,
{
    let now = Utc::now().naive_utc();
    video_gen_config::ActiveModel {
        owner_user_id: Set(input.access.owner_user_id),
        provider_id: Set(Some(input.access.provider_id)),
        service_id: Set(Some(input.access.service_id)),
        connection_id: Set(input.access.connection_id),
        config_revision: Set(input.access.revision),
        name: Set(input.name),
        backend: Set(input.backend),
        base_url: Set(Some(input.base_url)),
        api_key_encrypted: Set(input.api_key_encrypted),
        model: Set(input.model),
        max_concurrent: Set(input.max_concurrent),
        default_width: Set(input.default_width),
        default_height: Set(input.default_height),
        default_duration_secs: Set(input.default_duration_secs),
        min_duration_secs: Set(input.min_duration_secs),
        max_duration_secs: Set(input.max_duration_secs),
        duration_mode: Set(input.duration_mode),
        supported_durations_json: Set(input.supported_durations_json),
        default_fps: Set(input.default_fps),
        pricing_json: Set(input.pricing_json),
        is_default: Set(is_default),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await
    .map_err(AppError::from)
}

pub async fn update_video_config_record<C>(
    db: &C,
    existing: video_gen_config::Model,
    input: VideoConfigRecordInput,
) -> Result<video_gen_config::Model, AppError>
where
    C: ConnectionTrait,
{
    ensure_video_config_name_available(
        db,
        input.access.owner_user_id,
        &input.name,
        Some(existing.id),
    )
    .await?;

    let mut active: video_gen_config::ActiveModel = existing.into();
    active.owner_user_id = Set(input.access.owner_user_id);
    active.provider_id = Set(Some(input.access.provider_id));
    active.service_id = Set(Some(input.access.service_id));
    active.connection_id = Set(input.access.connection_id);
    active.config_revision = Set(input.access.revision);
    active.name = Set(input.name);
    active.backend = Set(input.backend);
    active.base_url = Set(Some(input.base_url));
    active.api_key_encrypted = Set(input.api_key_encrypted);
    active.model = Set(input.model);
    active.max_concurrent = Set(input.max_concurrent);
    active.default_width = Set(input.default_width);
    active.default_height = Set(input.default_height);
    active.default_duration_secs = Set(input.default_duration_secs);
    active.min_duration_secs = Set(input.min_duration_secs);
    active.max_duration_secs = Set(input.max_duration_secs);
    active.duration_mode = Set(input.duration_mode);
    active.supported_durations_json = Set(input.supported_durations_json);
    active.default_fps = Set(input.default_fps);
    active.pricing_json = Set(input.pricing_json);
    active.updated_at = Set(Utc::now().naive_utc());
    active.update(db).await.map_err(AppError::from)
}

pub async fn delete_video_config_record<C>(db: &C, config_id: i64) -> Result<(), AppError>
where
    C: ConnectionTrait,
{
    video_gen_config::Entity::delete_by_id(config_id)
        .exec(db)
        .await
        .map_err(AppError::from)?;
    Ok(())
}

async fn ensure_video_config_name_available<C>(
    db: &C,
    owner: Option<i64>,
    name: &str,
    except_id: Option<i64>,
) -> Result<(), AppError>
where
    C: ConnectionTrait,
{
    let mut query =
        video_gen_config::Entity::find().filter(video_gen_config::Column::Name.eq(name));
    query = query.filter(match owner {
        Some(owner) => video_gen_config::Column::OwnerUserId.eq(owner),
        None => video_gen_config::Column::OwnerUserId.is_null(),
    });
    if let Some(config_id) = except_id {
        query = query.filter(video_gen_config::Column::Id.ne(config_id));
    }
    let count = query.count(db).await.map_err(AppError::from)?;
    if count > 0 {
        return Err(AppError::InvalidArgument(format!(
            "视频配置名称已存在: {name}"
        )));
    }
    Ok(())
}
