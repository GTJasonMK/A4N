use std::collections::HashMap;

use a4n_config::provider_credentials::CredentialCipher;
use a4n_db::config::provider_access as records;
use a4n_domain::provider_access::{
    ModelModality, ProviderExecutionIdentity, builtin_providers, is_model_manufacturer,
    manufacturer_for_model, service_for_adapter,
};
use sea_orm::{ConnectionTrait, DbBackend, DbErr, Statement, Value};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[sea_orm_migration::async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        seed_manufacturers(db).await?;
        let mut connections = HashMap::new();
        for kind in [
            ModelModality::Llm,
            ModelModality::Image,
            ModelModality::Video,
            ModelModality::Embedding,
        ] {
            let table = records::model_table(kind);
            let rows = db.query_all(sql(&format!("SELECT id, provider_id, service_id, connection_id, model FROM {table} ORDER BY id"), [])).await?;
            for row in rows {
                let provider: String = row.try_get("", "provider_id")?;
                if is_model_manufacturer(&provider) {
                    continue;
                }
                let model: String = row.try_get("", "model")?;
                let Some(manufacturer) = manufacturer_for_model(kind, &model) else {
                    continue;
                };
                let service_id: String = row.try_get("", "service_id")?;
                let service = transfer_service(db, &provider, &service_id, manufacturer).await?;
                let connection = match row.try_get::<Option<i64>>("", "connection_id")? {
                    Some(id) => {
                        Some(transfer_connection(db, id, manufacturer, &mut connections).await?)
                    }
                    None => None,
                };
                db.execute(sql(&format!("UPDATE {table} SET provider_id=$2, service_id=$3, connection_id=$4, config_revision=config_revision+1 WHERE id=$1"),
                    [row.try_get::<i64>("", "id")?.into(), manufacturer.into(), service.into(), connection.into()])).await?;
            }
        }
        migrate_executions(db, &mut connections).await?;
        migrate_template_connections(db, &mut connections).await?;
        remove_unused_gateway_connections(db).await?;
        Ok(())
    }

    async fn down(&self, _: &SchemaManager) -> Result<(), DbErr> {
        Err(DbErr::Custom(
            "model_manufacturer_catalog 不可逆：连接凭证已按厂家重新绑定，请通过备份恢复".into(),
        ))
    }
}

fn sql(query: &str, values: impl IntoIterator<Item = Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Postgres, query, values)
}

fn error(error: impl std::fmt::Display) -> DbErr {
    DbErr::Custom(error.to_string())
}

async fn seed_manufacturers(db: &impl ConnectionTrait) -> Result<(), DbErr> {
    for catalog in builtin_providers() {
        db.execute(sql("INSERT INTO model_provider (id,name,enabled,revision) VALUES ($1,$2,true,1) ON CONFLICT (id) DO NOTHING", [catalog.id.clone().into(), catalog.name.clone().into()])).await?;
        let mut existing = records::provider_by_id(db, &catalog.id)
            .await
            .map_err(error)?;
        let original = existing.clone();
        if matches!(
            existing.name.as_str(),
            "Anthropic Claude" | "Google Gemini" | "通义千问" | "豆包 / 火山方舟"
        ) {
            existing.name = catalog.name;
        }
        for mut service in catalog.services {
            if let Some(saved) = existing
                .services
                .iter_mut()
                .find(|saved| saved.id == service.id)
            {
                if saved.adapter != service.adapter {
                    continue;
                }
                for preset in service.model_presets {
                    if let Some(existing) = saved
                        .model_presets
                        .iter_mut()
                        .find(|saved| saved.model == preset.model)
                    {
                        for alias in preset.aliases {
                            if !existing.aliases.contains(&alias) {
                                existing.aliases.push(alias);
                            }
                        }
                    } else {
                        saved.model_presets.push(preset);
                    }
                }
            } else {
                service.enabled = true;
                existing.services.push(service);
            }
        }
        if existing != original {
            records::update_provider(db, &existing)
                .await
                .map_err(error)?;
        }
    }
    Ok(())
}

async fn transfer_service(
    db: &impl ConnectionTrait,
    previous: &str,
    service_id: &str,
    manufacturer: &str,
) -> Result<String, DbErr> {
    let source = records::provider_by_id(db, previous).await.map_err(error)?;
    let mut service = source.service(service_id).map_err(error)?.clone();
    service.enabled &= source.enabled;
    let mut target = records::provider_by_id(db, manufacturer)
        .await
        .map_err(error)?;
    if let Some(existing) = target.services.iter().find(|candidate| {
        candidate.adapter == service.adapter
            && candidate.enabled == service.enabled
            && candidate.api_key_required == service.api_key_required
            && candidate.limits == service.limits
            && candidate.text_options == service.text_options
            && candidate.default_base_url == service.default_base_url
            && candidate.trusted_internal_origin == service.trusted_internal_origin
    }) {
        return Ok(existing.id.clone());
    }
    let fingerprint =
        a4n_db::generation::canonical_json_sha256(&serde_json::to_value(&service).map_err(error)?)
            .map_err(error)?;
    service.id = format!(
        "{}-{}",
        service_for_adapter(service.adapter),
        &fingerprint[..12]
    );
    if target.services.iter().any(|saved| saved.id == service.id) {
        return Ok(service.id);
    }
    service.name = service.adapter.display_name().into();
    service.model_presets = target
        .services
        .iter()
        .find(|saved| saved.adapter.modality() == service.adapter.modality())
        .map(|saved| saved.model_presets.clone())
        .unwrap_or_default();
    let id = service.id.clone();
    target.services.push(service);
    records::update_provider(db, &target).await.map_err(error)?;
    Ok(id)
}

async fn transfer_connection(
    db: &impl ConnectionTrait,
    previous: i64,
    manufacturer: &str,
    cache: &mut HashMap<(i64, String), i64>,
) -> Result<i64, DbErr> {
    let key = (previous, manufacturer.to_string());
    if let Some(id) = cache.get(&key) {
        return Ok(*id);
    }
    let row = db.query_one(sql("SELECT owner_user_id, provider_id, name, revision FROM provider_connection WHERE id=$1", [previous.into()])).await?.ok_or_else(|| DbErr::Custom(format!("连接 #{previous} 不存在")))?;
    let provider: String = row.try_get("", "provider_id")?;
    if provider == manufacturer {
        return Ok(previous);
    }
    let owner: Option<i64> = row.try_get("", "owner_user_id")?;
    let revision: i64 = row.try_get("", "revision")?;
    let id = records::allocate_connection_id(db).await.map_err(error)?;
    let original_name: String = row.try_get("", "name")?;
    let collision = db.query_one(sql("SELECT 1 FROM provider_connection WHERE owner_user_id IS NOT DISTINCT FROM $1 AND provider_id=$2 AND name=$3",[owner.into(),manufacturer.into(),original_name.clone().into()])).await?.is_some();
    let name = if collision {
        format!(
            "{} #{id}",
            original_name.chars().take(100).collect::<String>()
        )
    } else {
        original_name
    };
    db.execute(sql("INSERT INTO provider_connection (id,owner_user_id,provider_id,name,revision) VALUES ($1,$2,$3,$4,$5)", [id.into(),owner.into(),manufacturer.into(),name.into(),revision.into()])).await?;
    let versions = db.query_all(sql("SELECT version,base_url,credential_ciphertext,created_at FROM provider_connection_version WHERE connection_id=$1 ORDER BY version", [previous.into()])).await?;
    for version in versions {
        let number: i64 = version.try_get("", "version")?;
        let ciphertext: Option<Vec<u8>> = version.try_get("", "credential_ciphertext")?;
        let ciphertext = ciphertext
            .map(|value| {
                let cipher = CredentialCipher::from_env().map_err(error)?;
                let secret = cipher
                    .decrypt(owner, previous, number, &value)
                    .map_err(error)?;
                cipher.encrypt(owner, id, number, &secret).map_err(error)
            })
            .transpose()?;
        db.execute(sql("INSERT INTO provider_connection_version (connection_id,version,base_url,credential_ciphertext,created_at) VALUES ($1,$2,$3,$4,$5)",
            [id.into(),number.into(),version.try_get::<String>("", "base_url")?.into(),ciphertext.into(),version.try_get::<sea_orm::prelude::DateTime>("", "created_at")?.into()])).await?;
    }
    cache.insert(key, id);
    Ok(id)
}

async fn migrate_executions(
    db: &impl ConnectionTrait,
    connections: &mut HashMap<(i64, String), i64>,
) -> Result<(), DbErr> {
    let rows = db
        .query_all(sql(
            "SELECT video_id, config_json FROM video_provider_execution ORDER BY video_id",
            [],
        ))
        .await?;
    for row in rows {
        let mut config: serde_json::Value = row.try_get("", "config_json")?;
        let mut identity: ProviderExecutionIdentity =
            serde_json::from_value(config["identity"].clone()).map_err(error)?;
        if is_model_manufacturer(&identity.provider_id) {
            continue;
        }
        let model = config["model"]
            .as_str()
            .ok_or_else(|| DbErr::Custom("视频执行配置缺少模型 ID".into()))?;
        let Some(manufacturer) = manufacturer_for_model(ModelModality::Video, model) else {
            continue;
        };
        identity.service_id = transfer_service(
            db,
            &identity.provider_id,
            &identity.service_id,
            manufacturer,
        )
        .await?;
        identity.connection_id = Some(
            transfer_connection(
                db,
                identity
                    .connection_id
                    .ok_or_else(|| DbErr::Custom("视频执行配置缺少连接".into()))?,
                manufacturer,
                connections,
            )
            .await?,
        );
        identity.provider_id = manufacturer.into();
        identity.provider_revision = records::provider_by_id(db, manufacturer)
            .await
            .map_err(error)?
            .revision;
        identity.validate_for(ModelModality::Video).map_err(error)?;
        config["identity"] = serde_json::to_value(&identity).map_err(error)?;
        db.execute(sql("UPDATE video_provider_execution SET connection_id=$2, config_json=$3 WHERE video_id=$1", [row.try_get::<i64>("", "video_id")?.into(),identity.connection_id.into(),config.into()])).await?;
    }
    Ok(())
}

async fn migrate_template_connections(
    db: &impl ConnectionTrait,
    connections: &mut HashMap<(i64, String), i64>,
) -> Result<(), DbErr> {
    let rows = db
        .query_all(sql(
            "SELECT owner_user_id,modality,connection_id FROM account_template_connection",
            [],
        ))
        .await?;
    for row in rows {
        let kind: String = row.try_get("", "modality")?;
        let modality = match kind.as_str() {
            "llm" => ModelModality::Llm,
            "image" => ModelModality::Image,
            "video" => ModelModality::Video,
            _ => return Err(DbErr::Custom("模板绑定的模态无效".into())),
        };
        let table = records::model_table(modality);
        let Some(template) = db.query_one(sql(&format!("SELECT provider_id FROM {table} WHERE owner_user_id IS NULL AND is_default=true"), [])).await? else { continue; };
        let provider: String = template.try_get("", "provider_id")?;
        if !is_model_manufacturer(&provider) {
            continue;
        }
        let connection = transfer_connection(
            db,
            row.try_get("", "connection_id")?,
            &provider,
            connections,
        )
        .await?;
        db.execute(sql("UPDATE account_template_connection SET connection_id=$3 WHERE owner_user_id=$1 AND modality=$2", [row.try_get::<i64>("", "owner_user_id")?.into(),kind.into(),connection.into()])).await?;
    }
    Ok(())
}

async fn remove_unused_gateway_connections(db: &impl ConnectionTrait) -> Result<(), DbErr> {
    let rows = db
        .query_all(sql(
            "SELECT c.id,c.provider_id FROM provider_connection c
        WHERE NOT EXISTS (SELECT 1 FROM llm_config m WHERE m.connection_id=c.id)
          AND NOT EXISTS (SELECT 1 FROM image_gen_config m WHERE m.connection_id=c.id)
          AND NOT EXISTS (SELECT 1 FROM video_gen_config m WHERE m.connection_id=c.id)
          AND NOT EXISTS (SELECT 1 FROM embedding_config m WHERE m.connection_id=c.id)
          AND NOT EXISTS (SELECT 1 FROM video_provider_execution e WHERE e.connection_id=c.id)
          AND NOT EXISTS (SELECT 1 FROM account_template_connection t WHERE t.connection_id=c.id)",
            [],
        ))
        .await?;
    for row in rows {
        if !is_model_manufacturer(&row.try_get::<String>("", "provider_id")?) {
            db.execute(sql(
                "DELETE FROM provider_connection WHERE id=$1",
                [row.try_get::<i64>("", "id")?.into()],
            ))
            .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
