use super::contracts::ImageConfigRecordInput;
use a4n_db_models::models::ai::image_gen_config;
use a4n_error::AppError;
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, Set,
};

pub async fn list_image_config_records<C>(db: &C) -> Result<Vec<image_gen_config::Model>, AppError>
where
    C: ConnectionTrait,
{
    image_gen_config::Entity::find()
        .order_by_asc(image_gen_config::Column::Name)
        .all(db)
        .await
        .map_err(AppError::from)
}

pub async fn image_config_by_id<C>(
    db: &C,
    config_id: i64,
) -> Result<image_gen_config::Model, AppError>
where
    C: ConnectionTrait,
{
    image_gen_config::Entity::find_by_id(config_id)
        .one(db)
        .await
        .map_err(AppError::from)?
        .ok_or_else(|| AppError::NotFound(format!("图片配置 #{config_id} 不存在")))
}

pub async fn create_image_config_record<C>(
    db: &C,
    input: ImageConfigRecordInput,
) -> Result<image_gen_config::Model, AppError>
where
    C: ConnectionTrait,
{
    ensure_image_config_name_available(db, input.access.owner_user_id, &input.name, None).await?;
    insert_image_config_record(db, input, false).await
}

pub(crate) async fn insert_image_config_record<C>(
    db: &C,
    input: ImageConfigRecordInput,
    is_default: bool,
) -> Result<image_gen_config::Model, AppError>
where
    C: ConnectionTrait,
{
    let now = Utc::now().naive_utc();
    image_gen_config::ActiveModel {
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
        supported_sizes_json: Set(input.supported_sizes_json),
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

pub async fn update_image_config_record<C>(
    db: &C,
    existing: image_gen_config::Model,
    input: ImageConfigRecordInput,
) -> Result<image_gen_config::Model, AppError>
where
    C: ConnectionTrait,
{
    ensure_image_config_name_available(
        db,
        input.access.owner_user_id,
        &input.name,
        Some(existing.id),
    )
    .await?;

    let mut active: image_gen_config::ActiveModel = existing.into();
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
    active.supported_sizes_json = Set(input.supported_sizes_json);
    active.pricing_json = Set(input.pricing_json);
    active.updated_at = Set(Utc::now().naive_utc());
    active.update(db).await.map_err(AppError::from)
}

pub async fn delete_image_config_record<C>(db: &C, config_id: i64) -> Result<(), AppError>
where
    C: ConnectionTrait,
{
    image_gen_config::Entity::delete_by_id(config_id)
        .exec(db)
        .await
        .map_err(AppError::from)?;
    Ok(())
}

async fn ensure_image_config_name_available<C>(
    db: &C,
    owner: Option<i64>,
    name: &str,
    except_id: Option<i64>,
) -> Result<(), AppError>
where
    C: ConnectionTrait,
{
    let mut query =
        image_gen_config::Entity::find().filter(image_gen_config::Column::Name.eq(name));
    query = query.filter(match owner {
        Some(owner) => image_gen_config::Column::OwnerUserId.eq(owner),
        None => image_gen_config::Column::OwnerUserId.is_null(),
    });
    if let Some(config_id) = except_id {
        query = query.filter(image_gen_config::Column::Id.ne(config_id));
    }
    let count = query.count(db).await.map_err(AppError::from)?;
    if count > 0 {
        return Err(AppError::InvalidArgument(format!(
            "图片配置名称已存在: {name}"
        )));
    }
    Ok(())
}
