//! Persist caller provenance before optional Agent accounting is consulted.

use sea_orm::{ConnectionTrait, DbBackend, TransactionTrait};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[sea_orm_migration::async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        if manager.get_database_backend() != DbBackend::Postgres {
            return Err(DbErr::Custom(
                "Generation initiator migration requires PostgreSQL".into(),
            ));
        }
        let tx = manager.get_connection().begin().await?;
        tx.execute_unprepared(
            r#"
            ALTER TABLE generation_task_checkpoint ADD COLUMN initiator_package_id TEXT;
            ALTER TABLE generation_task_checkpoint ADD CONSTRAINT chk_generation_initiator_package
                CHECK (initiator_package_id IS NULL OR initiator_package_id = 'agent');

            DO $$
            BEGIN
                IF to_regclass('agent_execution') IS NOT NULL THEN
                    UPDATE generation_task_checkpoint g SET initiator_package_id = 'agent'
                    WHERE EXISTS (
                        SELECT 1 FROM agent_execution e
                        WHERE e.execution_kind IN ('model_call', 'tool_call')
                          AND e.resource_preconditions_json->>'generation_task_id' = g.task_id
                          AND e.resource_preconditions_json->>'generation_attempt' = g.attempt::text
                    );
                END IF;
            END;
            $$;

            CREATE FUNCTION preserve_generation_initiator_package() RETURNS trigger
            LANGUAGE plpgsql AS $$
            BEGIN
                IF NEW.initiator_package_id IS DISTINCT FROM OLD.initiator_package_id THEN
                    RAISE EXCEPTION 'Generation initiator package cannot change';
                END IF;
                RETURN NEW;
            END;
            $$;
            CREATE TRIGGER preserve_generation_initiator_package
                BEFORE UPDATE OF initiator_package_id ON generation_task_checkpoint
                FOR EACH ROW EXECUTE FUNCTION preserve_generation_initiator_package();
        "#,
        )
        .await?;
        tx.commit().await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "DROP TRIGGER preserve_generation_initiator_package ON generation_task_checkpoint; \
             DROP FUNCTION preserve_generation_initiator_package(); \
             ALTER TABLE generation_task_checkpoint DROP COLUMN initiator_package_id;",
            )
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::Statement;

    #[tokio::test]
    async fn generation_initiator_migration_preserves_core_without_agent_tables() {
        let db = crate::test_support::connect_unmigrated_test_database().await;
        db.execute_unprepared("CREATE TABLE generation_task_checkpoint (task_id TEXT PRIMARY KEY, attempt INT NOT NULL); INSERT INTO generation_task_checkpoint VALUES ('ordinary', 1)").await.unwrap();
        Migration.up(&SchemaManager::new(&db)).await.unwrap();
        let row = db.query_one(Statement::from_string(DbBackend::Postgres,
            "SELECT initiator_package_id FROM generation_task_checkpoint WHERE task_id = 'ordinary'"))
            .await.unwrap().unwrap();
        assert_eq!(
            row.try_get::<Option<String>>("", "initiator_package_id")
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn generation_initiator_backfill_matches_attempt_and_ignores_waits() {
        let db = crate::test_support::connect_unmigrated_test_database().await;
        db.execute_unprepared(r#"
            CREATE TABLE generation_task_checkpoint (task_id TEXT PRIMARY KEY, attempt INT NOT NULL);
            INSERT INTO generation_task_checkpoint VALUES ('owned', 1), ('other-attempt', 2), ('read-only', 1), ('ordinary', 1);
            CREATE TABLE agent_execution (execution_kind TEXT, resource_preconditions_json JSONB);
            INSERT INTO agent_execution VALUES
                ('tool_call', '{"generation_task_id":"owned","generation_attempt":1}'),
                ('model_call', '{"generation_task_id":"other-attempt","generation_attempt":1}'),
                ('wait', '{"generation_task_id":"read-only","generation_attempt":1}');
        "#).await.unwrap();
        Migration.up(&SchemaManager::new(&db)).await.unwrap();
        let rows = db.query_all(Statement::from_string(DbBackend::Postgres,
            "SELECT task_id, initiator_package_id FROM generation_task_checkpoint ORDER BY task_id"))
            .await.unwrap();
        let actual = rows
            .iter()
            .map(|row| {
                (
                    row.try_get::<String>("", "task_id").unwrap(),
                    row.try_get::<Option<String>>("", "initiator_package_id")
                        .unwrap(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            actual,
            vec![
                ("ordinary".into(), None),
                ("other-attempt".into(), None),
                ("owned".into(), Some("agent".into())),
                ("read-only".into(), None)
            ]
        );
        for sql in [
            "UPDATE generation_task_checkpoint SET initiator_package_id = NULL WHERE task_id = 'owned'",
            "UPDATE generation_task_checkpoint SET initiator_package_id = 'agent' WHERE task_id = 'ordinary'",
        ] {
            assert!(db.execute_unprepared(sql).await.is_err());
        }
    }
}
