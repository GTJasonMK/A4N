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
                       AND definition->'adapter' = $3::jsonb
                       AND NOT (definition ? 'model_presets')",
                        [
                            provider.id.clone().into(),
                            service.id.clone().into(),
                            definition["adapter"].clone().into(),
                            definition["model_presets"].clone().into(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn fills_existing_text_presets_without_overwriting_admin_edits_and_is_repeatable() {
        let db = crate::test_support::connect_test_database().await;
        db.execute_unprepared(
            "UPDATE model_provider_service SET definition = definition - 'model_presets';
             UPDATE model_provider SET name = '管理员名称', enabled = false, revision = 10 WHERE id = 'openai';
             UPDATE model_provider_service
             SET definition = jsonb_set(definition, '{default_base_url}', '\"https://admin.example/v1\"')
             WHERE provider_id = 'openai' AND id = 'responses';
             UPDATE model_provider_service
             SET definition = jsonb_set(definition, '{model_presets}', '[]')
             WHERE provider_id = 'qwen' AND id = 'text';",
        )
        .await
        .unwrap();
        let manager = SchemaManager::new(&db);
        Migration.up(&manager).await.unwrap();
        let openai = a4n_db::config::provider_access::provider_by_id(&db, "openai")
            .await
            .unwrap();
        assert_eq!(openai.name, "管理员名称");
        assert!(!openai.enabled);
        assert_eq!(openai.revision, 11);
        let responses = openai.service("responses").unwrap();
        assert_eq!(
            responses.default_base_url.as_deref(),
            Some("https://admin.example/v1")
        );
        assert!(
            !responses.model_presets.is_empty(),
            "existing text services must receive presets"
        );
        let qwen = a4n_db::config::provider_access::provider_by_id(&db, "qwen")
            .await
            .unwrap();
        assert!(
            qwen.service("text").unwrap().model_presets.is_empty(),
            "explicit admin choices must survive"
        );
        let before = a4n_db::config::provider_access::list_providers(&db)
            .await
            .unwrap();
        Migration.up(&manager).await.unwrap();
        assert_eq!(
            a4n_db::config::provider_access::list_providers(&db)
                .await
                .unwrap(),
            before
        );
    }
}
