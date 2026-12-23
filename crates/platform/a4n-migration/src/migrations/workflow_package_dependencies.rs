use sea_orm::{ConnectionTrait, TransactionTrait};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[sea_orm_migration::async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let tx = manager.get_connection().begin().await?;
        tx.execute_unprepared(
            r#"
            CREATE TABLE workflow_package_dependency (
                workflow_run_id BIGINT NOT NULL REFERENCES workflow_run(id) ON DELETE CASCADE,
                package_id TEXT NOT NULL,
                PRIMARY KEY (workflow_run_id, package_id)
            );
            CREATE INDEX idx_workflow_package_dependency_package
                ON workflow_package_dependency (package_id, workflow_run_id);

            -- Existing Canvas runs were admitted with all three generation packages.
            INSERT INTO workflow_package_dependency (workflow_run_id, package_id)
            SELECT run.id, dependency.package_id FROM workflow_run run
            CROSS JOIN (VALUES ('ai-workflow'), ('image-generation'), ('video-provider')) dependency(package_id)
            WHERE run.workflow_kind = 'video_canvas_graph' AND run.status = 'running';

            -- Preserve the previously enabled video service when it becomes selectable.
            INSERT INTO host_package_state (host_scope, package_id, installation_state, host_state, status_version, updated_at)
            SELECT DISTINCT host_scope, 'video-provider', 'installed', 'enabled', 1, CURRENT_TIMESTAMP
            FROM host_package_state
            WHERE package_id IN ('canvas', 'video') AND installation_state = 'installed'
                AND host_state IN ('enabled', 'enabling')
            ON CONFLICT (host_scope, package_id) DO NOTHING;
            "#,
        )
        .await?;
        tx.commit().await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let tx = manager.get_connection().begin().await?;
        tx.execute_unprepared(
            "DROP TABLE workflow_package_dependency; \
             DELETE FROM host_package_operation WHERE package_id = 'video-provider'; \
             DELETE FROM host_package_state WHERE package_id = 'video-provider';",
        )
        .await?;
        tx.commit().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::{DbBackend, Statement};

    #[tokio::test]
    async fn canvas_upgrade_preserves_running_dependencies_and_enabled_video() {
        let db = crate::test_support::connect_unmigrated_test_database().await;
        db.execute_unprepared(
            r#"
            CREATE TABLE workflow_run (id BIGINT PRIMARY KEY, workflow_kind TEXT, status TEXT);
            CREATE TABLE host_package_state (
                host_scope TEXT, package_id TEXT, installation_state TEXT, host_state TEXT,
                status_version BIGINT, updated_at TIMESTAMP, PRIMARY KEY (host_scope, package_id)
            );
            INSERT INTO workflow_run VALUES
                (1, 'video_canvas_graph', 'running'), (2, 'video_canvas_graph', 'completed');
            INSERT INTO host_package_state VALUES
                ('canvas-host', 'canvas', 'installed', 'enabled', 3, CURRENT_TIMESTAMP),
                ('video-host', 'video', 'installed', 'enabled', 3, CURRENT_TIMESTAMP),
                ('unused-host', 'canvas', 'installed', 'disabled', 3, CURRENT_TIMESTAMP);
            "#,
        )
        .await
        .unwrap();
        Migration.up(&SchemaManager::new(&db)).await.unwrap();
        let rows = db.query_all(Statement::from_string(
            DbBackend::Postgres,
            "SELECT workflow_run_id, package_id FROM workflow_package_dependency ORDER BY package_id",
        )).await.unwrap();
        let dependencies: Vec<(i64, String)> = rows
            .iter()
            .map(|row| {
                (
                    row.try_get("", "workflow_run_id").unwrap(),
                    row.try_get("", "package_id").unwrap(),
                )
            })
            .collect();
        assert_eq!(
            dependencies,
            vec![
                (1, "ai-workflow".into()),
                (1, "image-generation".into()),
                (1, "video-provider".into()),
            ]
        );
        let enabled = db.query_all(Statement::from_string(
            DbBackend::Postgres,
            "SELECT host_scope FROM host_package_state WHERE package_id = 'video-provider' AND host_state = 'enabled' ORDER BY host_scope",
        )).await.unwrap();
        assert_eq!(
            enabled
                .iter()
                .map(|row| row.try_get::<String>("", "host_scope").unwrap())
                .collect::<Vec<_>>(),
            ["canvas-host", "video-host"],
        );
    }
}
