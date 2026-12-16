//! Allow package file operations to use the same durable operation ledger as
//! enable/disable without coupling file installation to host admission state.

use sea_orm::{ConnectionTrait, DbBackend, Statement};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[sea_orm_migration::async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        if manager.get_database_backend() != DbBackend::Postgres {
            return Err(DbErr::Custom(
                "A4N package artifact operation migration only supports PostgreSQL".to_string(),
            ));
        }
        manager
            .get_connection()
            .execute(Statement::from_string(
                DbBackend::Postgres,
                "ALTER TABLE host_package_operation DROP CONSTRAINT IF EXISTS host_package_operation_action_check",
            ))
            .await?;
        manager
            .get_connection()
            .execute(Statement::from_string(
                DbBackend::Postgres,
                "ALTER TABLE host_package_operation ADD CONSTRAINT host_package_operation_action_check CHECK (action IN ('enable', 'disable', 'install', 'remove', 'update'))",
            ))
            .await
            .map(|_| ())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        if manager.get_database_backend() != DbBackend::Postgres {
            return Err(DbErr::Custom(
                "A4N package artifact operation migration only supports PostgreSQL".to_string(),
            ));
        }
        manager
            .get_connection()
            .execute(Statement::from_string(
                DbBackend::Postgres,
                "ALTER TABLE host_package_operation DROP CONSTRAINT IF EXISTS host_package_operation_action_check",
            ))
            .await?;
        manager
            .get_connection()
            .execute(Statement::from_string(
                DbBackend::Postgres,
                "ALTER TABLE host_package_operation ADD CONSTRAINT host_package_operation_action_check CHECK (action IN ('enable', 'disable'))",
            ))
            .await
            .map(|_| ())
    }
}
