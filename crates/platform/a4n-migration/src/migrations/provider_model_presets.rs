use a4n_domain::provider_access::builtin_providers;
use sea_orm::{ConnectionTrait, DbBackend, DbErr, Statement};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[sea_orm_migration::async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        for provider in builtin_providers() {
            let provider_inserted = db
                .execute(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO model_provider (id, name, enabled, revision) VALUES ($1, $2, true, 1) ON CONFLICT (id) DO NOTHING",
                [provider.id.clone().into(), provider.name.clone().into()],
            ))
                .await?
                .rows_affected()
                > 0;
            let mut changed = provider_inserted;
            for service in provider.services {
                let definition = serde_json::to_value(&service)
                    .map_err(|error| DbErr::Custom(error.to_string()))?;
                let adapter = service.adapter.backend_id();
                changed |= db
                    .execute(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "INSERT INTO model_provider_service (provider_id, id, definition) VALUES ($1, $2, $3) ON CONFLICT (provider_id, id) DO NOTHING",
                    [provider.id.clone().into(), service.id.clone().into(), definition.clone().into()],
                ))
                    .await?
                    .rows_affected()
                    > 0;
                changed |= db
                    .execute(Statement::from_sql_and_values(
                        DbBackend::Postgres,
                        "UPDATE model_provider_service
                     SET definition = definition || jsonb_build_object('model_presets', $4::jsonb)
                     WHERE provider_id = $1 AND id = $2
                       AND definition->>'adapter' = $3
                       AND (definition->'model_presets' IS NULL
                            OR jsonb_typeof(definition->'model_presets') <> 'array'
                            OR (jsonb_typeof(definition->'model_presets') = 'array'
                                AND jsonb_array_length(definition->'model_presets') = 0))",
                        [
                            provider.id.clone().into(),
                            service.id.clone().into(),
                            adapter.into(),
                            definition
                                .get("model_presets")
                                .cloned()
                                .unwrap_or_else(|| serde_json::json!([]))
                                .into(),
                        ],
                    ))
                    .await?
                    .rows_affected()
                    > 0;
            }
            if changed && !provider_inserted {
                db.execute(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "UPDATE model_provider SET revision = revision + 1, updated_at = now() WHERE id = $1",
                    [provider.id.into()],
                ))
                .await?;
            }
        }
        Ok(())
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        Err(DbErr::Custom(
            "provider_model_presets 不可逆：管理员可能已编辑厂家目录".into(),
        ))
    }
}
