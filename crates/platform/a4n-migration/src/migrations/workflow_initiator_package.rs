//! Keep optional caller provenance available without querying its private tables.

use sea_orm::{ConnectionTrait, DbBackend, TransactionTrait};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[sea_orm_migration::async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        if manager.get_database_backend() != DbBackend::Postgres {
            return Err(DbErr::Custom(
                "Workflow initiator migration requires PostgreSQL".into(),
            ));
        }
        let tx = manager.get_connection().begin().await?;
        tx.execute_unprepared(
            r#"
            ALTER TABLE workflow_run ADD COLUMN IF NOT EXISTS initiator_package_id TEXT;
            ALTER TABLE workflow_run DROP CONSTRAINT IF EXISTS chk_workflow_initiator_package;
            ALTER TABLE workflow_run ADD CONSTRAINT chk_workflow_initiator_package
                CHECK (initiator_package_id IS NULL OR initiator_package_id ~ '^[a-z][a-z0-9-]*$');

            DO $$
            BEGIN
                IF to_regclass('agent_execution') IS NOT NULL THEN
                    UPDATE workflow_run w SET initiator_package_id = 'agent'
                    WHERE EXISTS (
                        SELECT 1 FROM agent_execution e
                        WHERE e.tool_name IN ('run_canvas_graph', 'run_canvas_node')
                          AND e.resource_preconditions_json->>'workflow_run_id' = w.id::text
                    );
                END IF;
            END;
            $$;

            CREATE OR REPLACE FUNCTION preserve_workflow_initiator_package() RETURNS trigger
            LANGUAGE plpgsql AS $$
            BEGIN
                IF OLD.initiator_package_id IS NOT NULL
                   AND NEW.initiator_package_id IS DISTINCT FROM OLD.initiator_package_id THEN
                    RAISE EXCEPTION 'Workflow initiator package cannot change';
                END IF;
                RETURN NEW;
            END;
            $$;
            DROP TRIGGER IF EXISTS preserve_workflow_initiator_package ON workflow_run;
            CREATE TRIGGER preserve_workflow_initiator_package
                BEFORE UPDATE OF initiator_package_id ON workflow_run
                FOR EACH ROW EXECUTE FUNCTION preserve_workflow_initiator_package();
            "#,
        )
        .await?;
        tx.commit().await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "DROP TRIGGER preserve_workflow_initiator_package ON workflow_run; \
             DROP FUNCTION preserve_workflow_initiator_package(); \
             ALTER TABLE workflow_run DROP COLUMN initiator_package_id;",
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
    async fn core_workflow_migration_does_not_require_agent_storage() {
        let db = crate::test_support::connect_unmigrated_test_database().await;
        db.execute_unprepared("CREATE TABLE workflow_run (id BIGINT PRIMARY KEY); INSERT INTO workflow_run VALUES (1)")
            .await.unwrap();
        Migration.up(&SchemaManager::new(&db)).await.unwrap();
        let row = db
            .query_one(Statement::from_string(
                DbBackend::Postgres,
                "SELECT initiator_package_id FROM workflow_run WHERE id = 1",
            ))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            row.try_get::<Option<String>>("", "initiator_package_id")
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn legacy_starts_are_backfilled_and_cannot_lose_their_initiator() {
        let db = crate::test_support::connect_unmigrated_test_database().await;
        db.execute_unprepared(
            r#"CREATE TABLE workflow_run (id BIGINT PRIMARY KEY);
               CREATE TABLE agent_execution (tool_name TEXT, resource_preconditions_json JSONB);
               INSERT INTO workflow_run VALUES (1), (2), (3), (4);
               INSERT INTO agent_execution VALUES
                   ('run_canvas_graph', '{"workflow_run_id": 2}'),
                   ('wait_workflow_run', '{"workflow_run_id": 3}'),
                   ('run_canvas_node', '{"workflow_run_id": "4"}');"#,
        )
        .await
        .unwrap();
        let manager = SchemaManager::new(&db);
        Migration.up(&manager).await.unwrap();
        Migration.up(&manager).await.unwrap();
        let rows = db
            .query_all(Statement::from_string(
                DbBackend::Postgres,
                "SELECT initiator_package_id FROM workflow_run ORDER BY id",
            ))
            .await
            .unwrap();
        let packages: Vec<Option<String>> = rows
            .into_iter()
            .map(|row| row.try_get("", "initiator_package_id").unwrap())
            .collect();
        assert_eq!(
            packages,
            vec![None, Some("agent".into()), None, Some("agent".into())]
        );
        for value in ["NULL", "'canvas'"] {
            assert!(
                db.execute_unprepared(&format!(
                    "UPDATE workflow_run SET initiator_package_id = {value} WHERE id = 2"
                ))
                .await
                .unwrap_err()
                .to_string()
                .contains("cannot change")
            );
        }
        assert!(
            db.execute_unprepared("UPDATE workflow_run SET initiator_package_id = '' WHERE id = 1")
                .await
                .is_err()
        );
        Migration.down(&manager).await.unwrap();
        let row = db
            .query_one(Statement::from_string(
                DbBackend::Postgres,
                "SELECT COUNT(*) AS count FROM workflow_run",
            ))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.try_get::<i64>("", "count").unwrap(), 4);
    }
}
