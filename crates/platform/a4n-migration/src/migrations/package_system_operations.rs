//! Startup recovery has no user actor; preserve that distinction in the operation ledger.

use sea_orm::{ConnectionTrait, DbBackend, Statement};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[sea_orm_migration::async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute(Statement::from_string(
            DbBackend::Postgres,
            "ALTER TABLE host_package_operation ALTER COLUMN requested_by_user_id DROP NOT NULL",
        )).await.map(|_| ())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute(Statement::from_string(
                DbBackend::Postgres,
                "ALTER TABLE host_package_operation ALTER COLUMN requested_by_user_id SET NOT NULL",
            ))
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn upgrade_preserves_user_operations_and_allows_system_operations() {
        let db = crate::test_support::connect_unmigrated_test_database().await;
        db.execute_unprepared(
            "CREATE TABLE host_package_operation (id BIGINT PRIMARY KEY, requested_by_user_id BIGINT NOT NULL); \
             INSERT INTO host_package_operation VALUES (1, 7)",
        )
        .await
        .unwrap();
        let manager = SchemaManager::new(&db);
        Migration.up(&manager).await.unwrap();
        db.execute_unprepared("INSERT INTO host_package_operation VALUES (2, NULL)")
            .await
            .unwrap();
        let rows = db
            .query_all(Statement::from_string(
                DbBackend::Postgres,
                "SELECT requested_by_user_id FROM host_package_operation ORDER BY id",
            ))
            .await
            .unwrap();
        assert_eq!(
            rows[0]
                .try_get::<Option<i64>>("", "requested_by_user_id")
                .unwrap(),
            Some(7)
        );
        assert_eq!(
            rows[1]
                .try_get::<Option<i64>>("", "requested_by_user_id")
                .unwrap(),
            None
        );
        assert!(Migration.down(&manager).await.is_err());
        assert_eq!(
            db.query_all(Statement::from_string(
                DbBackend::Postgres,
                "SELECT id FROM host_package_operation"
            ))
            .await
            .unwrap()
            .len(),
            2
        );
    }
}
