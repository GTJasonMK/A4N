use sea_orm::{ConnectionTrait, DbErr};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[sea_orm_migration::async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // Split existing chapter histories without rewriting their content, IDs or revisions.
        manager.get_connection().execute_unprepared(
            "UPDATE content_document SET scope_key = CASE WHEN chapter_id IS NULL
                THEN 'project:' || call_key ELSE 'chapter:' || chapter_id::text || ':' || call_key END
             WHERE scope_key = call_key AND left(scope_key, 7) <> 'import:'"
        ).await?;
        Ok(())
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        Err(DbErr::Custom(
            "章节成果拥有独立版本，不能重新合并历史范围".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn content_document_scope_upgrade_preserves_documents_and_imports() {
        let db = crate::test_support::connect_unmigrated_test_database().await;
        db.execute_unprepared("CREATE TABLE content_document (id bigint, call_key text, scope_key text, chapter_id bigint, revision bigint, data_json jsonb);
            INSERT INTO content_document VALUES
            (1, 'analysis', 'analysis', 11, 1, '{\"text\":\"甲\"}'),
            (2, 'analysis', 'analysis', 12, 2, '{\"text\":\"乙\"}'),
            (3, 'analysis', 'analysis', NULL, 3, '{\"text\":\"项目\"}'),
            (4, 'import:one', 'import:one', NULL, 1, '{\"text\":\"导入\"}');").await.unwrap();
        let snapshot = || {
            sea_orm::Statement::from_string(sea_orm::DbBackend::Postgres,
            "SELECT jsonb_agg(to_jsonb(d) - 'scope_key' ORDER BY id) AS value FROM content_document d".to_owned())
        };
        let before: serde_json::Value = db
            .query_one(snapshot())
            .await
            .unwrap()
            .unwrap()
            .try_get("", "value")
            .unwrap();
        let manager = SchemaManager::new(&db);
        Migration.up(&manager).await.unwrap();
        Migration.up(&manager).await.unwrap();
        let after: serde_json::Value = db
            .query_one(snapshot())
            .await
            .unwrap()
            .unwrap()
            .try_get("", "value")
            .unwrap();
        assert_eq!(before, after);
        let scopes = db
            .query_all(sea_orm::Statement::from_string(
                sea_orm::DbBackend::Postgres,
                "SELECT scope_key FROM content_document ORDER BY id".to_owned(),
            ))
            .await
            .unwrap()
            .into_iter()
            .map(|row| row.try_get::<String>("", "scope_key").unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            scopes,
            [
                "chapter:11:analysis",
                "chapter:12:analysis",
                "project:analysis",
                "import:one"
            ]
        );
    }
}
