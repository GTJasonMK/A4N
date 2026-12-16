use sea_orm::{ConnectionTrait, DbBackend, Statement};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[sea_orm_migration::async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        let state = db
            .query_one(Statement::from_string(
                DbBackend::Postgres,
                "SELECT status FROM canvas_project_split_state WHERE id = 1".to_string(),
            ))
            .await?
            .ok_or_else(|| DbErr::Custom("Canvas 项目拆分迁移状态缺失".into()))?;
        let state: String = state.try_get("", "status")?;
        let family_sql = match state.as_str() {
            "pending" => super::standalone_comic_project::VALIDATE_FAMILY_SQL,
            "complete" => super::canvas_project_split::FINAL_NOVEL_PROJECT_FAMILY_FUNCTION_SQL,
            _ => return Err(DbErr::Custom(format!("未知 Canvas 拆分迁移状态：{state}"))),
        };
        db.execute_unprepared(family_sql).await?;
        Ok(())
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        Err(DbErr::Custom("独立漫画项目身份规则修复不可回滚".into()))
    }
}
