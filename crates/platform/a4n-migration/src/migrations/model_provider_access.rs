use a4n_config::provider_credentials::CredentialCipher;
use a4n_db::config::provider_access::{self as records, ConnectionWrite};
use a4n_domain::provider_access::{ModelModality, bootstrap_providers, legacy_provider_service};
use sea_orm::{DbBackend, Statement};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[sea_orm_migration::async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(SCHEMA).await?;
        for provider in bootstrap_providers() {
            records::insert_provider(db, &provider)
                .await
                .map_err(migration_error)?;
        }
        for kind in [
            ModelModality::Llm,
            ModelModality::Image,
            ModelModality::Video,
            ModelModality::Embedding,
        ] {
            let table = records::model_table(kind);
            db.execute_unprepared(&format!(
                "ALTER TABLE {table}
                 ADD COLUMN IF NOT EXISTS owner_user_id BIGINT,
                 ADD COLUMN IF NOT EXISTS provider_id TEXT,
                 ADD COLUMN IF NOT EXISTS service_id TEXT,
                 ADD COLUMN IF NOT EXISTS connection_id BIGINT,
                 ADD COLUMN IF NOT EXISTS config_revision BIGINT NOT NULL DEFAULT 1,
                 ADD CONSTRAINT {table}_owner_fk FOREIGN KEY (owner_user_id) REFERENCES \"user\"(id) ON DELETE RESTRICT,
                 ADD CONSTRAINT {table}_connection_fk FOREIGN KEY (connection_id) REFERENCES provider_connection(id) ON DELETE RESTRICT,
                 ADD CONSTRAINT {table}_provider_service_fk FOREIGN KEY (provider_id, service_id)
                 REFERENCES model_provider_service(provider_id, id) ON DELETE RESTRICT"
            )).await?;
            migrate_configs(db, kind).await?;
            db.execute_unprepared(&format!(
                "ALTER TABLE {table} ALTER COLUMN provider_id SET NOT NULL, ALTER COLUMN service_id SET NOT NULL;
                 CREATE INDEX {table}_owner_updated_idx ON {table} (owner_user_id, updated_at DESC);
                 CREATE UNIQUE INDEX {table}_owner_name_idx ON {table} (owner_user_id, name) NULLS NOT DISTINCT"
            )).await?;
        }
        db.execute_unprepared("ALTER TABLE embedding_config ADD CONSTRAINT embedding_device_path_owner_check CHECK (owner_user_id IS NULL OR local_model_path IS NULL)").await?;
        migrate_video_executions(db).await?;
        Ok(())
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        Err(DbErr::Custom(
            "model_provider_access 不可逆：凭证和账号归属只能通过备份恢复".into(),
        ))
    }
}

async fn migrate_video_executions(db: &impl ConnectionTrait) -> Result<(), DbErr> {
    use a4n_db::cleanup_outbox::{CLEANUP_STATUS_COMPLETED, GENERATION_PROVIDER_JOB_CLEANUP_KIND};
    use a4n_domain::config::ModelConfigRecord;
    use a4n_domain::video_workflow::{
        VIDEO_STATUS_CANCELLED, VIDEO_STATUS_COMPLETED, VIDEO_STATUS_FAILED,
    };
    // Historical artifacts need no credentials; resumable jobs and outstanding cleanup do.
    let rows = db
        .query_all(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT v.id, v.metadata_json, v.provider_job_id FROM generated_video v
         WHERE v.provider_job_id IS NOT NULL AND (
             v.status NOT IN ($1, $2, $3) OR EXISTS (
                 SELECT 1 FROM project_cleanup_outbox c
                 WHERE c.cleanup_kind = $4 AND c.status <> $5
                   AND c.payload_json->>'provider_job_id' = v.provider_job_id
                   AND (c.project_id IS NULL OR c.project_id = v.project_id)
             )
         ) ORDER BY v.id",
            [
                VIDEO_STATUS_COMPLETED.into(),
                VIDEO_STATUS_FAILED.into(),
                VIDEO_STATUS_CANCELLED.into(),
                GENERATION_PROVIDER_JOB_CLEANUP_KIND.into(),
                CLEANUP_STATUS_COMPLETED.into(),
            ],
        ))
        .await?;
    for row in rows {
        let video_id: i64 = row.try_get("", "id")?;
        let metadata: Option<serde_json::Value> = row.try_get("", "metadata_json")?;
        let config_id = match metadata
            .as_ref()
            .and_then(|metadata| metadata.get("config_id"))
        {
            Some(value) => value.as_i64().filter(|id| *id > 0).ok_or_else(|| {
                DbErr::Custom(format!("视频 #{video_id} 的原配置 ID 无效，迁移已停止"))
            })?,
            None => {
                return Err(DbErr::Custom(format!(
                    "视频 #{video_id} 缺少原配置 ID，不能使用当前默认配置推断其执行身份，迁移已停止"
                )));
            }
        };
        let stored = records::model_record(db, None, ModelModality::Video, config_id)
            .await
            .map_err(|error| {
                DbErr::Custom(format!(
                    "视频 #{video_id} 引用的原配置 #{config_id} 无法读取：{error}，迁移已停止"
                ))
            })?;
        let bound = a4n_config_read_core::provider_access::resolve_model_binding(
            db,
            None,
            &stored.record.access().binding(),
            ModelModality::Video,
            stored.record.access().revision,
            false,
        )
        .await
        .map_err(migration_error)?;
        let ModelConfigRecord::Video(mut record) = stored.record else {
            unreachable!("video record")
        };
        record.base_url = bound.base_url;
        record.api_key_encrypted = None;
        let config = a4n_config_read_core::video_provider_config(record, bound.identity)
            .map_err(migration_error)?;
        a4n_config_read_core::provider_access::save_video_execution(db, video_id, &config)
            .await
            .map_err(migration_error)?;
        let job_id: String = row.try_get("", "provider_job_id")?;
        db.execute(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE video_provider_execution SET provider_job_id = $2 WHERE video_id = $1",
            [video_id.into(), job_id.into()],
        ))
        .await?;
    }
    Ok(())
}

async fn migrate_configs(db: &impl ConnectionTrait, kind: ModelModality) -> Result<(), DbErr> {
    let table = records::model_table(kind);
    let backend_column = if kind == ModelModality::Llm {
        "provider"
    } else {
        "backend"
    };
    let rows = db.query_all(Statement::from_string(DbBackend::Postgres, format!(
        "SELECT id, name, {backend_column} AS backend, base_url, api_key_encrypted FROM {table} ORDER BY id"
    ))).await?;
    for row in rows {
        let id: i64 = row.try_get("", "id")?;
        let name: String = row.try_get("", "name")?;
        let backend: String = row.try_get("", "backend")?;
        let (provider_id, service_id) =
            legacy_provider_service(kind, &backend).map_err(DbErr::Custom)?;
        let provider = records::provider_by_id(db, provider_id)
            .await
            .map_err(migration_error)?;
        let service = provider.service(service_id).map_err(DbErr::Custom)?;
        let connection_id = if service.adapter.requires_connection() {
            let base_url: Option<String> = row.try_get("", "base_url")?;
            let base_url = a4n_domain::provider_access::validate_connection_url(
                base_url.as_deref().ok_or_else(|| {
                    DbErr::Custom(format!("{table} #{id} 缺少连接地址，迁移已停止"))
                })?,
            )
            .map_err(DbErr::Custom)?;
            let connection_id = records::allocate_connection_id(db)
                .await
                .map_err(migration_error)?;
            let secret: Option<String> = row.try_get("", "api_key_encrypted")?;
            let ciphertext = secret
                .filter(|value| !value.trim().is_empty())
                .map(|secret| {
                    CredentialCipher::from_env()?.encrypt(None, connection_id, 1, secret.trim())
                })
                .transpose()
                .map_err(migration_error)?;
            records::insert_connection(
                db,
                ConnectionWrite {
                    id: connection_id,
                    owner_user_id: None,
                    provider_id,
                    name: &format!("{} / {name}", kind.as_str()),
                    base_url: &base_url,
                    credential_ciphertext: ciphertext,
                    version: 1,
                },
            )
            .await
            .map_err(migration_error)?;
            Some(connection_id)
        } else {
            None
        };
        db.execute(Statement::from_sql_and_values(DbBackend::Postgres,
            format!("UPDATE {table} SET provider_id = $2, service_id = $3, connection_id = $4, api_key_encrypted = NULL WHERE id = $1"),
            [id.into(), provider_id.into(), service_id.into(), connection_id.into()],
        )).await?;
    }
    Ok(())
}

fn migration_error(error: impl std::fmt::Display) -> DbErr {
    DbErr::Custom(error.to_string())
}

const SCHEMA: &str = r#"
CREATE TABLE model_provider (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    enabled BOOLEAN NOT NULL,
    revision BIGINT NOT NULL CHECK (revision > 0),
    updated_at TIMESTAMP NOT NULL DEFAULT now()
);
CREATE TABLE model_provider_service (
    provider_id TEXT NOT NULL REFERENCES model_provider(id) ON DELETE CASCADE,
    id TEXT NOT NULL,
    definition JSONB NOT NULL CHECK (definition->>'id' = id),
    PRIMARY KEY (provider_id, id)
);
CREATE TABLE provider_connection (
    id BIGSERIAL PRIMARY KEY,
    owner_user_id BIGINT REFERENCES "user"(id) ON DELETE RESTRICT,
    provider_id TEXT NOT NULL REFERENCES model_provider(id) ON DELETE RESTRICT,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    revision BIGINT NOT NULL CHECK (revision > 0),
    updated_at TIMESTAMP NOT NULL DEFAULT now()
);
CREATE INDEX provider_connection_owner_idx ON provider_connection (owner_user_id, provider_id);
CREATE UNIQUE INDEX provider_connection_owner_name_idx ON provider_connection (owner_user_id, provider_id, name) NULLS NOT DISTINCT;
ALTER TABLE provider_connection ADD CONSTRAINT provider_connection_id_owner_unique UNIQUE (id, owner_user_id);
CREATE TABLE provider_connection_version (
    connection_id BIGINT NOT NULL REFERENCES provider_connection(id) ON DELETE CASCADE,
    version BIGINT NOT NULL CHECK (version > 0),
    base_url TEXT NOT NULL,
    credential_ciphertext BYTEA,
    created_at TIMESTAMP NOT NULL DEFAULT now(),
    PRIMARY KEY (connection_id, version)
);
ALTER TABLE provider_connection ADD CONSTRAINT provider_connection_current_version_fk
    FOREIGN KEY (id, revision) REFERENCES provider_connection_version(connection_id, version)
    DEFERRABLE INITIALLY DEFERRED;
CREATE TABLE video_provider_execution (
    video_id BIGINT PRIMARY KEY,
    project_id BIGINT NOT NULL,
    provider_job_id TEXT,
    owner_user_id BIGINT REFERENCES "user"(id) ON DELETE RESTRICT,
    connection_id BIGINT NOT NULL,
    connection_version BIGINT NOT NULL,
    config_json JSONB NOT NULL,
    FOREIGN KEY (connection_id, connection_version) REFERENCES provider_connection_version(connection_id, version) ON DELETE RESTRICT,
    FOREIGN KEY (connection_id, owner_user_id) REFERENCES provider_connection(id, owner_user_id) ON DELETE RESTRICT
);
CREATE INDEX video_provider_execution_job_idx ON video_provider_execution (project_id, provider_job_id);
CREATE INDEX video_provider_execution_connection_idx ON video_provider_execution (connection_id, owner_user_id);
CREATE TABLE account_model_selection (
    owner_user_id BIGINT NOT NULL REFERENCES "user"(id) ON DELETE CASCADE,
    modality TEXT NOT NULL CHECK (modality IN ('llm', 'image', 'video', 'embedding')),
    config_id BIGINT,
    source TEXT NOT NULL DEFAULT 'personal' CHECK (source IN ('personal', 'system')),
    CHECK ((source = 'personal' AND config_id IS NOT NULL AND config_id > 0) OR (source = 'system' AND config_id IS NULL)),
    PRIMARY KEY (owner_user_id, modality)
);
CREATE TABLE account_template_connection (
    owner_user_id BIGINT NOT NULL REFERENCES "user"(id) ON DELETE CASCADE,
    modality TEXT NOT NULL CHECK (modality IN ('llm', 'image', 'video')),
    connection_id BIGINT NOT NULL,
    PRIMARY KEY (owner_user_id, modality),
    FOREIGN KEY (connection_id, owner_user_id) REFERENCES provider_connection(id, owner_user_id) ON DELETE RESTRICT
);
CREATE TABLE model_settings_import_receipt (
    owner_user_id BIGINT NOT NULL REFERENCES "user"(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL UNIQUE,
    fingerprint TEXT NOT NULL,
    receipt JSONB NOT NULL,
    created_at TIMESTAMP NOT NULL DEFAULT now(),
    PRIMARY KEY (owner_user_id, source_id)
);
"#;
