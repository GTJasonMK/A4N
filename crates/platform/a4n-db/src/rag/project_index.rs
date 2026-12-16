use a4n_db_models::models::project::novel_project;
use sea_orm::{ConnectionTrait, DbErr, EntityTrait, QuerySelect};

pub async fn project_index_revision(
    db: &impl ConnectionTrait,
    project_id: i64,
) -> Result<i64, DbErr> {
    novel_project::Entity::find_by_id(project_id)
        .select_only()
        .column(novel_project::Column::ContentRevision)
        .into_tuple::<i64>()
        .one(db)
        .await?
        .ok_or_else(|| DbErr::RecordNotFound(format!("项目不存在: {project_id}")))
}
