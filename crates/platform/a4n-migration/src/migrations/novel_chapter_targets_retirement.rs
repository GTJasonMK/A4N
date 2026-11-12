//! Retire book-length targets without changing chapters or creative blueprint fields.

use sea_orm::{ConnectionTrait, DbBackend};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[sea_orm_migration::async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        if manager.get_database_backend() != DbBackend::Postgres {
            return Err(DbErr::Custom("章节目标清理仅支持 PostgreSQL".into()));
        }
        manager.get_connection().execute_unprepared(UP_SQL).await?;
        Ok(())
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        Err(DbErr::Custom(
            "章节目标已退役，不能恢复已删除的目标值".into(),
        ))
    }
}

const UP_SQL: &str = r#"
UPDATE blueprint_version
SET blueprint_data = (blueprint_data::jsonb
    - 'total_chapters' - 'target_chapters' - 'needs_part_outlines' - 'chapters_per_part')::json
WHERE blueprint_data::jsonb ?| ARRAY['total_chapters', 'target_chapters', 'needs_part_outlines', 'chapters_per_part'];

UPDATE novel_project
SET raw_blueprint = (raw_blueprint::jsonb
    - 'total_chapters' - 'target_chapters' - 'needs_part_outlines' - 'chapters_per_part')::text
WHERE raw_blueprint IS NOT NULL
  AND raw_blueprint::jsonb ?| ARRAY['total_chapters', 'target_chapters', 'needs_part_outlines', 'chapters_per_part'];

ALTER TABLE novel_project
    DROP COLUMN IF EXISTS target_chapters,
    DROP COLUMN IF EXISTS total_chapters,
    DROP COLUMN IF EXISTS chapters_per_part;
ALTER TABLE novel_blueprint
    DROP COLUMN IF EXISTS total_chapters,
    DROP COLUMN IF EXISTS needs_part_outlines,
    DROP COLUMN IF EXISTS chapters_per_part;
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::{Statement, TransactionTrait};
    use serde_json::{Value, json};

    #[tokio::test]
    async fn fresh_database_replays_history_and_finishes_without_chapter_targets() {
        let db = crate::test_support::connect_test_database().await;
        let row = db.query_one(Statement::from_string(DbBackend::Postgres,
            "SELECT count(*) AS retired FROM information_schema.columns
             WHERE table_schema=current_schema() AND table_name IN ('novel_project','novel_blueprint')
               AND column_name IN ('target_chapters','total_chapters','needs_part_outlines','chapters_per_part')"))
            .await.unwrap().unwrap();
        assert_eq!(row.try_get::<i64>("", "retired").unwrap(), 0);
    }

    #[tokio::test]
    async fn retires_targets_preserves_creative_data_and_is_repeatable() {
        let db = crate::test_support::connect_unmigrated_test_database().await;
        let transaction = db.begin().await.unwrap();
        transaction.execute_unprepared(
            "CREATE TABLE novel_project (id BIGINT PRIMARY KEY, target_chapters INTEGER, total_chapters INTEGER, chapters_per_part INTEGER, raw_blueprint TEXT);
             CREATE TABLE novel_blueprint (id BIGINT PRIMARY KEY, total_chapters INTEGER, needs_part_outlines BOOLEAN, chapters_per_part INTEGER, full_synopsis TEXT);
             CREATE TABLE blueprint_version (id BIGINT PRIMARY KEY, blueprint_data JSON);
             CREATE TABLE chapter (id BIGINT PRIMARY KEY, chapter_number INTEGER, content TEXT);
             INSERT INTO chapter VALUES (1, 10001, '保留第一万零一章正文');
             INSERT INTO novel_blueprint VALUES (1, 100, true, 25, '尚未完结的故事');"
        ).await.unwrap();
        let creative = json!({
            "title":"持续连载", "genre":"悬疑", "full_synopsis":"尚未完结的故事",
            "world_setting":{"core_rules":["原规则"]},
            "characters":[{"name":"林岚"}], "relationships":[]
        });
        let mut legacy = creative.clone();
        legacy["total_chapters"] = json!(100);
        legacy["needs_part_outlines"] = json!(true);
        legacy["chapters_per_part"] = json!(25);
        transaction
            .execute(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO novel_project VALUES (1, 100, 100, 25, $1)",
                [legacy.to_string().into()],
            ))
            .await
            .unwrap();
        transaction
            .execute(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO blueprint_version VALUES (1, $1)",
                [legacy.into()],
            ))
            .await
            .unwrap();
        for _ in 0..2 {
            Migration
                .up(&SchemaManager::new(&transaction))
                .await
                .unwrap();
            let row = transaction
                .query_one(Statement::from_string(
                    DbBackend::Postgres,
                    "SELECT p.raw_blueprint::jsonb AS live, v.blueprint_data::jsonb AS version,
                        b.full_synopsis, c.chapter_number, c.content
                 FROM novel_project p, blueprint_version v, novel_blueprint b, chapter c",
                ))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(row.try_get::<Value>("", "live").unwrap(), creative);
            assert_eq!(row.try_get::<Value>("", "version").unwrap(), creative);
            assert_eq!(
                row.try_get::<String>("", "full_synopsis").unwrap(),
                "尚未完结的故事"
            );
            assert_eq!(row.try_get::<i32>("", "chapter_number").unwrap(), 10001);
            assert_eq!(
                row.try_get::<String>("", "content").unwrap(),
                "保留第一万零一章正文"
            );
        }
        let columns = transaction.query_one(Statement::from_string(DbBackend::Postgres,
            "SELECT count(*) AS retired FROM information_schema.columns
             WHERE table_schema=current_schema() AND table_name IN ('novel_project','novel_blueprint')
               AND column_name IN ('target_chapters','total_chapters','needs_part_outlines','chapters_per_part')"))
            .await.unwrap().unwrap();
        assert_eq!(columns.try_get::<i64>("", "retired").unwrap(), 0);
        transaction.rollback().await.unwrap();
    }
}
