use a4n_db_models::models::ai::{embedding_config, image_gen_config, llm_config, video_gen_config};
use a4n_domain::config::{ModelConfigRecord, StoredProviderModel};
use a4n_domain::provider_access::{
    ConfigScope, ModelModality, ModelProvider, ProviderConnectionSummary, ProviderService,
};
use a4n_error::AppError;
use sea_orm::{ConnectionTrait, DbBackend, FromQueryResult, QueryResult, Statement, Value};

fn statement(sql: &str, values: impl IntoIterator<Item = Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Postgres, sql, values)
}

fn conflict(operation: &str) -> AppError {
    AppError::InvalidState {
        current: "配置版本已变化，请重新读取".into(),
        operation: operation.into(),
    }
}

/// The caller holds one transaction for the complete offline key rotation.
pub async fn rotate_credential_key(
    db: &impl ConnectionTrait,
    previous: &a4n_config::provider_credentials::CredentialCipher,
    next: &a4n_config::provider_credentials::CredentialCipher,
) -> Result<usize, AppError> {
    db.execute_unprepared("LOCK TABLE provider_connection_version IN ACCESS EXCLUSIVE MODE")
        .await?;
    let rows = db.query_all(statement(
        "SELECT c.owner_user_id, v.connection_id, v.version, v.credential_ciphertext
         FROM provider_connection_version v JOIN provider_connection c ON c.id = v.connection_id
         WHERE v.credential_ciphertext IS NOT NULL ORDER BY v.connection_id, v.version FOR UPDATE OF v", [],
    )).await?;
    let count = rows.len();
    for row in rows {
        let owner: Option<i64> = row.try_get("", "owner_user_id")?;
        let id: i64 = row.try_get("", "connection_id")?;
        let version: i64 = row.try_get("", "version")?;
        let ciphertext: Vec<u8> = row.try_get("", "credential_ciphertext")?;
        let secret = previous.decrypt(owner, id, version, &ciphertext)?;
        let ciphertext = next.encrypt(owner, id, version, &secret)?;
        db.execute(statement("UPDATE provider_connection_version SET credential_ciphertext = $3 WHERE connection_id = $1 AND version = $2", [id.into(), version.into(), ciphertext.into()])).await?;
    }
    Ok(count)
}

pub async fn lock_import_source(db: &impl ConnectionTrait, source: &str) -> Result<(), AppError> {
    db.execute(statement(
        "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
        [format!("a4n:model-import:{source}").into()],
    ))
    .await?;
    Ok(())
}

pub async fn import_receipt(
    db: &impl ConnectionTrait,
    owner: i64,
    source: &str,
    fingerprint: &str,
) -> Result<Option<serde_json::Value>, AppError> {
    let row = db.query_one(statement("SELECT owner_user_id, fingerprint, receipt FROM model_settings_import_receipt WHERE source_id = $1", [source.into()])).await?;
    let Some(row) = row else {
        return Ok(None);
    };
    if row.try_get::<i64>("", "owner_user_id")? != owner {
        return Err(AppError::Forbidden("本机配置已归入另一个账号".into()));
    }
    if row.try_get::<String>("", "fingerprint")? != fingerprint {
        return Err(AppError::InvalidArgument(
            "同一来源的迁移内容已变化，请保留原数据并检查迁移状态".into(),
        ));
    }
    Ok(Some(row.try_get("", "receipt")?))
}

pub async fn save_import_receipt(
    db: &impl ConnectionTrait,
    owner: i64,
    source: &str,
    fingerprint: &str,
    receipt: serde_json::Value,
) -> Result<(), AppError> {
    db.execute(statement("INSERT INTO model_settings_import_receipt (owner_user_id, source_id, fingerprint, receipt) VALUES ($1, $2, $3, $4)",
        [owner.into(), source.into(), fingerprint.into(), receipt.into()],
    )).await?;
    Ok(())
}

pub async fn save_video_execution(
    db: &impl ConnectionTrait,
    video_id: i64,
    identity: &a4n_domain::provider_access::ProviderExecutionIdentity,
    config: serde_json::Value,
) -> Result<(), AppError> {
    identity
        .validate_for(ModelModality::Video)
        .map_err(AppError::InvalidArgument)?;
    db.execute(statement(
        "INSERT INTO video_provider_execution (video_id, project_id, owner_user_id, connection_id, connection_version, config_json)
         SELECT id, project_id, $2, $3, $4, $5 FROM generated_video WHERE id = $1 ON CONFLICT (video_id) DO NOTHING",
        [video_id.into(), identity.owner_user_id.into(), identity.connection_id.into(), identity.connection_version.into(), config.clone().into()],
    )).await?;
    if saved_video_execution(db, video_id).await? != config {
        return Err(AppError::InvalidState {
            current: "视频已绑定另一个执行配置".into(),
            operation: "保存视频调用身份".into(),
        });
    }
    Ok(())
}

pub async fn saved_video_execution(
    db: &impl ConnectionTrait,
    video_id: i64,
) -> Result<serde_json::Value, AppError> {
    let row = db
        .query_one(statement(
            "SELECT config_json FROM video_provider_execution WHERE video_id = $1",
            [video_id.into()],
        ))
        .await?
        .ok_or_else(|| {
            AppError::ConfigError(format!("视频 #{video_id} 缺少提交时的执行配置，无法恢复"))
        })?;
    Ok(row.try_get("", "config_json")?)
}

pub async fn lock_video_connection(
    db: &impl ConnectionTrait,
    owner: Option<i64>,
    connection_id: i64,
) -> Result<(), AppError> {
    db.query_one(statement("SELECT id FROM provider_connection WHERE id = $1 AND owner_user_id IS NOT DISTINCT FROM $2 FOR UPDATE", [connection_id.into(), owner.into()])).await?
        .ok_or_else(|| AppError::NotFound("视频连接不存在".into()))?;
    Ok(())
}

pub async fn has_video_execution(
    db: &impl ConnectionTrait,
    video_id: i64,
) -> Result<bool, AppError> {
    let row = db
        .query_one(statement(
            "SELECT EXISTS(SELECT 1 FROM video_provider_execution WHERE video_id = $1) AS present",
            [video_id.into()],
        ))
        .await?
        .ok_or_else(|| AppError::ConfigError("无法读取视频执行身份".into()))?;
    Ok(row.try_get("", "present")?)
}

pub async fn active_video_execution_ids(
    db: &impl ConnectionTrait,
    config_id: i64,
    owner: Option<i64>,
    connection_id: i64,
) -> Result<Vec<i64>, AppError> {
    let rows = db.query_all(statement(
        "SELECT v.id FROM generated_video v JOIN video_provider_execution e ON e.video_id = v.id
         WHERE e.config_json->>'id' = $1 AND e.owner_user_id IS NOT DISTINCT FROM $2 AND e.connection_id = $3
         AND v.status IN ('pending', 'running') ORDER BY v.created_at, v.id",
        [config_id.to_string().into(), owner.into(), connection_id.into()],
    )).await?;
    rows.into_iter()
        .map(|row| row.try_get("", "id").map_err(AppError::from))
        .collect()
}

pub async fn video_execution_id_for_job(
    db: &impl ConnectionTrait,
    project_id: Option<i64>,
    job_id: &str,
) -> Result<i64, AppError> {
    let rows = db.query_all(statement(
        "SELECT video_id FROM video_provider_execution WHERE ($1::bigint IS NULL OR project_id = $1) AND provider_job_id = $2 LIMIT 2",
        [project_id.into(), job_id.into()],
    )).await?;
    match rows.as_slice() {
        [row] => Ok(row.try_get("", "video_id")?),
        [] => Err(AppError::NotFound("找不到视频任务的原执行身份".into())),
        _ => Err(AppError::ConfigError(
            "视频任务 ID 对应多个执行身份，拒绝选择连接".into(),
        )),
    }
}

pub const fn model_table(kind: ModelModality) -> &'static str {
    match kind {
        ModelModality::Llm => "llm_config",
        ModelModality::Image => "image_gen_config",
        ModelModality::Video => "video_gen_config",
        ModelModality::Embedding => "embedding_config",
    }
}

pub enum ModelWrite {
    Llm(super::LlmConfigRecordInput),
    Image(super::ImageConfigRecordInput),
    Video(super::VideoConfigRecordInput),
    Embedding(super::EmbeddingConfigRecordInput),
}

pub async fn save_model_record(
    db: &impl ConnectionTrait,
    input: ModelWrite,
    existing_id: Option<i64>,
) -> Result<i64, AppError> {
    match (input, existing_id) {
        (ModelWrite::Llm(input), None) => Ok(super::create_llm_config_record(db, input).await?.id),
        (ModelWrite::Llm(input), Some(id)) => {
            Ok(
                super::update_llm_config_record(db, super::llm_config_by_id(db, id).await?, input)
                    .await?
                    .id,
            )
        }
        (ModelWrite::Image(input), None) => {
            Ok(super::create_image_config_record(db, input).await?.id)
        }
        (ModelWrite::Image(input), Some(id)) => Ok(super::update_image_config_record(
            db,
            super::image_config_by_id(db, id).await?,
            input,
        )
        .await?
        .id),
        (ModelWrite::Video(input), None) => {
            Ok(super::create_video_config_record(db, input).await?.id)
        }
        (ModelWrite::Video(input), Some(id)) => Ok(super::update_video_config_record(
            db,
            super::video_config_by_id(db, id).await?,
            input,
        )
        .await?
        .id),
        (ModelWrite::Embedding(input), None) => {
            Ok(super::create_embedding_config_record(db, input).await?.id)
        }
        (ModelWrite::Embedding(input), Some(id)) => Ok(super::update_embedding_config_record(
            db,
            super::embedding_config_by_id(db, id).await?,
            input,
        )
        .await?
        .id),
    }
}

pub async fn lock_provider_reference(db: &impl ConnectionTrait, id: &str) -> Result<(), AppError> {
    db.query_one(statement(
        "SELECT id FROM model_provider WHERE id = $1 FOR SHARE",
        [id.into()],
    ))
    .await?
    .ok_or_else(|| AppError::NotFound("厂家不存在".into()))?;
    Ok(())
}

pub async fn list_providers(db: &impl ConnectionTrait) -> Result<Vec<ModelProvider>, AppError> {
    let rows = db.query_all(statement(
        "SELECT p.id, p.name, p.enabled, p.revision,
         COALESCE(jsonb_agg(s.definition ORDER BY s.id) FILTER (WHERE s.id IS NOT NULL), '[]'::jsonb) AS services
         FROM model_provider p LEFT JOIN model_provider_service s ON s.provider_id = p.id
         GROUP BY p.id ORDER BY p.name, p.id", [],
    )).await?;
    rows.into_iter().map(provider_from_row).collect()
}

pub async fn provider_by_id(
    db: &impl ConnectionTrait,
    id: &str,
) -> Result<ModelProvider, AppError> {
    let row = db.query_one(statement(
        "SELECT p.id, p.name, p.enabled, p.revision,
         COALESCE(jsonb_agg(s.definition ORDER BY s.id) FILTER (WHERE s.id IS NOT NULL), '[]'::jsonb) AS services
         FROM model_provider p LEFT JOIN model_provider_service s ON s.provider_id = p.id
         WHERE p.id = $1 GROUP BY p.id", [id.into()],
    )).await?.ok_or_else(|| AppError::NotFound("厂家不存在".into()))?;
    provider_from_row(row)
}

fn provider_from_row(row: QueryResult) -> Result<ModelProvider, AppError> {
    let services: serde_json::Value = row.try_get("", "services")?;
    Ok(ModelProvider {
        id: row.try_get("", "id")?,
        name: row.try_get("", "name")?,
        enabled: row.try_get("", "enabled")?,
        revision: row.try_get("", "revision")?,
        services: serde_json::from_value(services).map_err(AppError::Serialization)?,
    })
}

pub async fn insert_provider(
    db: &impl ConnectionTrait,
    provider: &ModelProvider,
) -> Result<(), AppError> {
    provider.validate().map_err(AppError::InvalidArgument)?;
    db.execute(statement(
        "INSERT INTO model_provider (id, name, enabled, revision) VALUES ($1, $2, $3, 1)",
        [
            provider.id.clone().into(),
            provider.name.clone().into(),
            provider.enabled.into(),
        ],
    ))
    .await?;
    for service in &provider.services {
        insert_service(db, &provider.id, service).await?;
    }
    Ok(())
}

async fn insert_service(
    db: &impl ConnectionTrait,
    provider_id: &str,
    service: &ProviderService,
) -> Result<(), AppError> {
    db.execute(statement(
        "INSERT INTO model_provider_service (provider_id, id, definition) VALUES ($1, $2, $3)",
        [
            provider_id.into(),
            service.id.clone().into(),
            serde_json::to_value(service)
                .map_err(AppError::Serialization)?
                .into(),
        ],
    ))
    .await?;
    Ok(())
}

pub async fn update_provider(
    db: &impl ConnectionTrait,
    provider: &ModelProvider,
) -> Result<ModelProvider, AppError> {
    provider.validate().map_err(AppError::InvalidArgument)?;
    let locked = db.query_one(statement(
        "UPDATE model_provider SET name = $2, enabled = $3, revision = revision + 1, updated_at = now()
         WHERE id = $1 AND revision = $4 RETURNING id",
        [provider.id.clone().into(), provider.name.clone().into(), provider.enabled.into(), provider.revision.into()],
    )).await?;
    if locked.is_none() {
        return Err(conflict("修改厂家"));
    }
    let existing = provider_by_id(db, &provider.id).await?;
    for previous in &existing.services {
        let next = provider
            .services
            .iter()
            .find(|service| service.id == previous.id);
        if next.is_none_or(|service| service.adapter != previous.adapter) {
            for kind in [
                ModelModality::Llm,
                ModelModality::Image,
                ModelModality::Video,
                ModelModality::Embedding,
            ] {
                let sql = format!(
                    "SELECT 1 FROM {} WHERE provider_id = $1 AND service_id = $2 LIMIT 1",
                    model_table(kind)
                );
                if db
                    .query_one(statement(
                        &sql,
                        [provider.id.clone().into(), previous.id.clone().into()],
                    ))
                    .await?
                    .is_some()
                {
                    return Err(AppError::InvalidArgument(
                        "被模型引用的接入服务不能删除或更换适配器，请新增服务后迁移模型".into(),
                    ));
                }
            }
        }
        if next.is_none() {
            db.execute(statement(
                "DELETE FROM model_provider_service WHERE provider_id = $1 AND id = $2",
                [provider.id.clone().into(), previous.id.clone().into()],
            ))
            .await?;
        }
    }
    for service in &provider.services {
        db.execute(statement(
            "INSERT INTO model_provider_service (provider_id, id, definition) VALUES ($1, $2, $3)
             ON CONFLICT (provider_id, id) DO UPDATE SET definition = EXCLUDED.definition",
            [
                provider.id.clone().into(),
                service.id.clone().into(),
                serde_json::to_value(service)
                    .map_err(AppError::Serialization)?
                    .into(),
            ],
        ))
        .await?;
    }
    provider_by_id(db, &provider.id).await
}

pub async fn delete_provider(
    db: &impl ConnectionTrait,
    id: &str,
    expected_revision: i64,
) -> Result<(), AppError> {
    let affected = db
        .execute(statement(
            "DELETE FROM model_provider WHERE id = $1 AND revision = $2",
            [id.into(), expected_revision.into()],
        ))
        .await?
        .rows_affected();
    if affected == 0 {
        return Err(conflict("删除厂家"));
    }
    Ok(())
}

pub struct ConnectionVersionRecord {
    pub summary: ProviderConnectionSummary,
    pub owner_user_id: Option<i64>,
    pub credential_ciphertext: Option<Vec<u8>>,
}

fn connection_from_row(row: QueryResult) -> Result<ConnectionVersionRecord, AppError> {
    let owner_user_id: Option<i64> = row.try_get("", "owner_user_id")?;
    let credential_ciphertext: Option<Vec<u8>> = row.try_get("", "credential_ciphertext")?;
    Ok(ConnectionVersionRecord {
        summary: ProviderConnectionSummary {
            id: row.try_get("", "id")?,
            provider_id: row.try_get("", "provider_id")?,
            name: row.try_get("", "name")?,
            base_url: row.try_get("", "base_url")?,
            scope: if owner_user_id.is_some() {
                ConfigScope::Personal
            } else {
                ConfigScope::System
            },
            has_api_key: credential_ciphertext.is_some(),
            revision: row.try_get("", "version")?,
        },
        owner_user_id,
        credential_ciphertext,
    })
}

pub async fn list_connections(
    db: &impl ConnectionTrait,
    owner: Option<i64>,
) -> Result<Vec<ProviderConnectionSummary>, AppError> {
    let rows = db.query_all(statement(
        "SELECT c.id, c.provider_id, c.name, c.owner_user_id, v.version, v.base_url, v.credential_ciphertext
         FROM provider_connection c JOIN provider_connection_version v ON v.connection_id = c.id AND v.version = c.revision
         WHERE c.owner_user_id IS NOT DISTINCT FROM $1 ORDER BY c.name, c.id", [owner.into()],
    )).await?;
    rows.into_iter()
        .map(|row| connection_from_row(row).map(|record| record.summary))
        .collect()
}

pub async fn connection_version(
    db: &impl ConnectionTrait,
    owner: Option<i64>,
    id: i64,
    version: Option<i64>,
) -> Result<ConnectionVersionRecord, AppError> {
    let row = db.query_one(statement(
        "SELECT c.id, c.provider_id, c.name, c.owner_user_id, v.version, v.base_url, v.credential_ciphertext
         FROM provider_connection c JOIN provider_connection_version v ON v.connection_id = c.id AND v.version = COALESCE($3, c.revision)
         WHERE c.id = $1 AND c.owner_user_id IS NOT DISTINCT FROM $2",
        [id.into(), owner.into(), version.into()],
    )).await?.ok_or_else(|| AppError::NotFound("连接或连接版本不存在".into()))?;
    connection_from_row(row)
}

pub async fn allocate_connection_id(db: &impl ConnectionTrait) -> Result<i64, AppError> {
    let row = db
        .query_one(statement(
            "SELECT nextval('provider_connection_id_seq') AS id",
            [],
        ))
        .await?
        .ok_or_else(|| AppError::ConfigError("无法分配连接 ID".into()))?;
    Ok(row.try_get("", "id")?)
}

pub struct ConnectionWrite<'a> {
    pub id: i64,
    pub owner_user_id: Option<i64>,
    pub provider_id: &'a str,
    pub name: &'a str,
    pub base_url: &'a str,
    pub credential_ciphertext: Option<Vec<u8>>,
    pub version: i64,
}

pub async fn insert_connection(
    db: &impl ConnectionTrait,
    input: ConnectionWrite<'_>,
) -> Result<(), AppError> {
    db.execute(statement(
        "INSERT INTO provider_connection (id, owner_user_id, provider_id, name, revision) VALUES ($1, $2, $3, $4, 1)",
        [input.id.into(), input.owner_user_id.into(), input.provider_id.into(), input.name.into()],
    )).await?;
    insert_connection_version(db, input).await
}

async fn insert_connection_version(
    db: &impl ConnectionTrait,
    input: ConnectionWrite<'_>,
) -> Result<(), AppError> {
    db.execute(statement(
        "INSERT INTO provider_connection_version (connection_id, version, base_url, credential_ciphertext)
         VALUES ($1, $2, $3, $4)",
        [input.id.into(), input.version.into(), input.base_url.into(), input.credential_ciphertext.into()],
    )).await?;
    Ok(())
}

pub async fn update_connection(
    db: &impl ConnectionTrait,
    input: ConnectionWrite<'_>,
    expected_revision: i64,
) -> Result<(), AppError> {
    if input.version != expected_revision + 1 {
        return Err(AppError::InvalidArgument("连接版本必须连续递增".into()));
    }
    let changed = db
        .execute(statement(
            "UPDATE provider_connection SET name = $3, revision = $4, updated_at = now()
         WHERE id = $1 AND owner_user_id IS NOT DISTINCT FROM $2 AND revision = $5",
            [
                input.id.into(),
                input.owner_user_id.into(),
                input.name.into(),
                input.version.into(),
                expected_revision.into(),
            ],
        ))
        .await?
        .rows_affected();
    if changed == 0 {
        return Err(conflict("修改连接"));
    }
    insert_connection_version(db, input).await
}

pub async fn delete_connection(
    db: &impl crate::DbTransactionExecutor,
    owner: Option<i64>,
    id: i64,
    expected_revision: i64,
) -> Result<(), AppError> {
    let connection = db.query_one(statement(
        "SELECT revision FROM provider_connection WHERE id = $1 AND owner_user_id IS NOT DISTINCT FROM $2 FOR UPDATE",
        [id.into(), owner.into()],
    )).await?.ok_or_else(|| AppError::NotFound("API 连接不存在".into()))?;
    if connection.try_get::<i64>("", "revision")? != expected_revision {
        return Err(conflict("删除连接"));
    }
    let references = db.query_one(statement(
        "SELECT EXISTS(SELECT 1 FROM llm_config WHERE connection_id = $1) AS llm,
                EXISTS(SELECT 1 FROM image_gen_config WHERE connection_id = $1) AS image,
                EXISTS(SELECT 1 FROM video_gen_config WHERE connection_id = $1) AS video,
                EXISTS(SELECT 1 FROM embedding_config WHERE connection_id = $1) AS embedding,
                EXISTS(SELECT 1 FROM account_template_connection WHERE connection_id = $1) AS template",
        [id.into()],
    )).await?.ok_or_else(|| AppError::ConfigError("无法检查连接引用".into()))?;
    let mut models = Vec::new();
    for (kind, label) in [
        ("llm", "文本模型"),
        ("image", "图片模型"),
        ("video", "视频模型"),
        ("embedding", "Embedding 模型"),
    ] {
        if references.try_get::<bool>("", kind)? {
            models.push(label);
        }
    }
    if !models.is_empty() {
        return Err(AppError::InvalidArgument(format!(
            "该连接仍被{}使用，请先删除相关模型配置或将其改用其他连接",
            models.join("、")
        )));
    }
    if references.try_get::<bool>("", "template")? {
        return Err(AppError::InvalidArgument(
            "该连接仍被系统模板绑定使用，请先为系统模板改绑其他连接".into(),
        ));
    }
    // Deleted videos retain credentials until every remote cleanup intent has finished.
    db.execute(statement(
        "DELETE FROM video_provider_execution e WHERE e.connection_id = $1
         AND e.owner_user_id IS NOT DISTINCT FROM $2
         AND NOT EXISTS (SELECT 1 FROM generated_video v WHERE v.id = e.video_id)
         AND NOT EXISTS (SELECT 1 FROM project_cleanup_outbox o
             WHERE o.cleanup_kind = 'generation_provider_job_cleanup' AND o.status <> 'completed'
             AND (o.project_id IS NULL OR o.project_id = e.project_id)
             AND o.payload_json->>'provider_job_id' = e.provider_job_id)",
        [id.into(), owner.into()],
    ))
    .await?;
    if db
        .query_one(statement(
            "SELECT 1 FROM video_provider_execution WHERE connection_id = $1 LIMIT 1",
            [id.into()],
        ))
        .await?
        .is_some()
    {
        return Err(AppError::InvalidArgument(
            "该连接仍被视频记录或远程清理任务使用，无法删除；可以新建连接用于后续生成".into(),
        ));
    }
    let changed = db.execute(statement(
        "DELETE FROM provider_connection WHERE id = $1 AND owner_user_id IS NOT DISTINCT FROM $2 AND revision = $3",
        [id.into(), owner.into(), expected_revision.into()],
    )).await?.rows_affected();
    if changed == 0 {
        return Err(conflict("删除连接"));
    }
    Ok(())
}

pub async fn model_records(
    db: &impl ConnectionTrait,
    owner: Option<i64>,
    kind: ModelModality,
    config_id: Option<i64>,
) -> Result<Vec<StoredProviderModel>, AppError> {
    let table = model_table(kind);
    let sql = format!(
        "SELECT m.*, s.definition AS access_service, p.enabled AS access_provider_enabled,
         p.revision AS access_provider_revision, v.version AS access_connection_version,
         v.base_url AS access_base_url, (v.credential_ciphertext IS NOT NULL) AS access_has_key
         , CASE WHEN m.owner_user_id IS NULL THEN m.is_default ELSE EXISTS (
           SELECT 1 FROM account_model_selection d WHERE d.owner_user_id = m.owner_user_id AND d.modality = $3 AND d.config_id = m.id
         ) END AS access_is_default
         FROM {table} m
         JOIN model_provider p ON p.id = m.provider_id
         JOIN model_provider_service s ON s.provider_id = m.provider_id AND s.id = m.service_id
         LEFT JOIN provider_connection c ON c.id = m.connection_id AND c.owner_user_id IS NOT DISTINCT FROM m.owner_user_id AND c.provider_id = m.provider_id
         LEFT JOIN provider_connection_version v ON v.connection_id = c.id AND v.version = c.revision
         WHERE m.owner_user_id IS NOT DISTINCT FROM $1 AND ($2::bigint IS NULL OR m.id = $2)
         ORDER BY m.name, m.id"
    );
    db.query_all(statement(
        &sql,
        [owner.into(), config_id.into(), kind.as_str().into()],
    ))
    .await?
    .into_iter()
    .map(|row| stored_model_from_row(row, kind))
    .collect()
}

pub async fn model_record(
    db: &impl ConnectionTrait,
    owner: Option<i64>,
    kind: ModelModality,
    id: i64,
) -> Result<StoredProviderModel, AppError> {
    model_records(db, owner, kind, Some(id))
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| AppError::NotFound("模型配置不存在".into()))
}

fn stored_model_from_row(
    row: QueryResult,
    kind: ModelModality,
) -> Result<StoredProviderModel, AppError> {
    use super::read_records;
    let service: ProviderService =
        serde_json::from_value(row.try_get::<serde_json::Value>("", "access_service")?)
            .map_err(AppError::Serialization)?;
    if service.adapter.modality() != kind {
        return Err(AppError::ConfigError("模型配置与接入服务模态不一致".into()));
    }
    let base_url: Option<String> = row.try_get("", "access_base_url")?;
    let backend = service.adapter.backend_id().to_string();
    let is_default: bool = row.try_get("", "access_is_default")?;
    let record = match kind {
        ModelModality::Llm => {
            let mut record = read_records::llm_config_read_record(
                &llm_config::Model::from_query_result(&row, "")?,
            )?;
            record.provider = backend;
            record.base_url = base_url
                .clone()
                .ok_or_else(|| AppError::ConfigError("文本模型缺少同归属的连接".into()))?;
            record.api_key_encrypted = None;
            record.is_default = is_default;
            ModelConfigRecord::Llm(record)
        }
        ModelModality::Image => {
            let mut record = read_records::image_config_read_record(
                &image_gen_config::Model::from_query_result(&row, "")?,
            )?;
            record.backend = backend;
            record.base_url = base_url.clone();
            record.api_key_encrypted = None;
            record.is_default = is_default;
            ModelConfigRecord::Image(record)
        }
        ModelModality::Video => {
            let mut record = read_records::video_config_read_record(
                &video_gen_config::Model::from_query_result(&row, "")?,
            )?;
            record.backend = backend;
            record.base_url = base_url.clone();
            record.api_key_encrypted = None;
            record.is_default = is_default;
            ModelConfigRecord::Video(record)
        }
        ModelModality::Embedding => {
            let mut record = read_records::embedding_config_read_record(
                &embedding_config::Model::from_query_result(&row, "")?,
            )?;
            record.backend = backend;
            record.base_url = base_url.clone();
            record.api_key_encrypted = None;
            record.is_default = is_default;
            ModelConfigRecord::Embedding(record)
        }
    };
    Ok(StoredProviderModel {
        record,
        service,
        base_url,
        provider_enabled: row.try_get("", "access_provider_enabled")?,
        provider_revision: row.try_get("", "access_provider_revision")?,
        connection_version: row.try_get("", "access_connection_version")?,
        has_api_key: row.try_get("", "access_has_key")?,
    })
}

pub async fn lock_model_record(
    db: &impl ConnectionTrait,
    owner: Option<i64>,
    kind: ModelModality,
    id: i64,
    expected_revision: i64,
) -> Result<(), AppError> {
    let sql = format!(
        "SELECT config_revision FROM {} WHERE id = $1 AND owner_user_id IS NOT DISTINCT FROM $2 FOR UPDATE",
        model_table(kind)
    );
    let row = db
        .query_one(statement(&sql, [id.into(), owner.into()]))
        .await?
        .ok_or_else(|| AppError::NotFound("模型配置不存在".into()))?;
    if row.try_get::<i64>("", "config_revision")? != expected_revision {
        return Err(conflict("修改模型配置"));
    }
    Ok(())
}

pub async fn set_account_default(
    db: &impl ConnectionTrait,
    owner: i64,
    kind: ModelModality,
    config_id: i64,
) -> Result<(), AppError> {
    model_record(db, Some(owner), kind, config_id).await?;
    db.execute(statement(
        "INSERT INTO account_model_selection (owner_user_id, modality, config_id, source) VALUES ($1, $2, $3, 'personal')
         ON CONFLICT (owner_user_id, modality) DO UPDATE SET config_id = EXCLUDED.config_id, source = 'personal'",
        [owner.into(), kind.as_str().into(), config_id.into()],
    )).await?;
    Ok(())
}

pub async fn assign_first_account_default(
    db: &impl ConnectionTrait,
    owner: Option<i64>,
    kind: ModelModality,
    config_id: i64,
) -> Result<bool, AppError> {
    let Some(owner) = owner else {
        return Ok(false);
    };
    Ok(db.execute(statement(
        "INSERT INTO account_model_selection (owner_user_id, modality, config_id, source) VALUES ($1, $2, $3, 'personal')
         ON CONFLICT (owner_user_id, modality) DO NOTHING",
        [owner.into(), kind.as_str().into(), config_id.into()],
    )).await?.rows_affected() == 1)
}

pub async fn import_account_default(
    db: &impl ConnectionTrait,
    owner: i64,
    kind: ModelModality,
    config_id: Option<i64>,
) -> Result<(), AppError> {
    db.execute(statement(
        "INSERT INTO account_model_selection (owner_user_id, modality, config_id, source) VALUES ($1, $2, $3, $4)
         ON CONFLICT (owner_user_id, modality) DO NOTHING",
        [owner.into(), kind.as_str().into(), config_id.into(), if config_id.is_some() { "personal" } else { "system" }.into()],
    )).await?;
    Ok(())
}

pub async fn import_template_connection(
    db: &impl ConnectionTrait,
    owner: i64,
    kind: ModelModality,
    connection_id: i64,
) -> Result<(), AppError> {
    db.execute(statement(
        "INSERT INTO account_template_connection (owner_user_id, modality, connection_id) VALUES ($1, $2, $3)
         ON CONFLICT (owner_user_id, modality) DO NOTHING",
        [owner.into(), kind.as_str().into(), connection_id.into()],
    )).await?;
    Ok(())
}

pub async fn account_default_selection(
    db: &impl ConnectionTrait,
    owner: i64,
    kind: ModelModality,
) -> Result<Option<(Option<i64>, bool)>, AppError> {
    let row = db.query_one(statement(
        "SELECT config_id, (source = 'system') AS uses_system FROM account_model_selection WHERE owner_user_id = $1 AND modality = $2",
        [owner.into(), kind.as_str().into()],
    )).await?;
    row.map(|row| {
        Ok((
            row.try_get("", "config_id")?,
            row.try_get("", "uses_system")?,
        ))
    })
    .transpose()
}

pub async fn account_template_connection_id(
    db: &impl ConnectionTrait,
    owner: i64,
    kind: ModelModality,
) -> Result<Option<i64>, AppError> {
    let row = db.query_one(statement(
        "SELECT connection_id FROM account_template_connection WHERE owner_user_id = $1 AND modality = $2",
        [owner.into(), kind.as_str().into()],
    )).await?;
    row.map(|row| row.try_get("", "connection_id").map_err(AppError::from))
        .transpose()
}

pub async fn bind_account_template_connection(
    db: &impl ConnectionTrait,
    owner: i64,
    kind: ModelModality,
    connection_id: i64,
) -> Result<(), AppError> {
    db.execute(statement(
        "INSERT INTO account_template_connection (owner_user_id, modality, connection_id) VALUES ($1, $2, $3)
         ON CONFLICT (owner_user_id, modality) DO UPDATE SET connection_id = EXCLUDED.connection_id",
        [owner.into(), kind.as_str().into(), connection_id.into()],
    )).await?;
    Ok(())
}

pub async fn select_account_template(
    db: &impl ConnectionTrait,
    owner: i64,
    kind: ModelModality,
) -> Result<(), AppError> {
    if account_template_connection_id(db, owner, kind)
        .await?
        .is_none()
    {
        return Err(AppError::ConfigError(
            "请先为系统默认模板绑定个人连接".into(),
        ));
    }
    db.execute(statement(
        "INSERT INTO account_model_selection (owner_user_id, modality, config_id, source) VALUES ($1, $2, NULL, 'system')
         ON CONFLICT (owner_user_id, modality) DO UPDATE SET config_id = NULL, source = 'system'",
        [owner.into(), kind.as_str().into()],
    )).await?;
    Ok(())
}

pub async fn system_default_model_id(
    db: &impl ConnectionTrait,
    kind: ModelModality,
) -> Result<i64, AppError> {
    let sql = format!(
        "SELECT id FROM {} WHERE owner_user_id IS NULL AND is_default",
        model_table(kind)
    );
    let row = db
        .query_one(statement(&sql, []))
        .await?
        .ok_or_else(|| AppError::ConfigError(format!("未配置系统默认 {} 模型", kind.as_str())))?;
    Ok(row.try_get("", "id")?)
}

pub async fn set_system_default(
    db: &impl ConnectionTrait,
    kind: ModelModality,
    id: i64,
) -> Result<(), AppError> {
    lock_system_config(db, kind).await?;
    model_record(db, None, kind, id).await?;
    let table = model_table(kind);
    db.execute(statement(
        &format!(
            "UPDATE {table} SET is_default = false WHERE owner_user_id IS NULL AND is_default"
        ),
        [],
    ))
    .await?;
    db.execute(statement(
        &format!("UPDATE {table} SET is_default = true WHERE owner_user_id IS NULL AND id = $1"),
        [id.into()],
    ))
    .await?;
    Ok(())
}

pub async fn lock_system_config(
    db: &impl ConnectionTrait,
    kind: ModelModality,
) -> Result<(), AppError> {
    let lock_id = match kind {
        ModelModality::Llm => 1,
        ModelModality::Image => 2,
        ModelModality::Video => 3,
        ModelModality::Embedding => 4,
    };
    db.execute(statement(
        "SELECT pg_advisory_xact_lock(1095781966, $1)",
        [lock_id.into()],
    ))
    .await?;
    Ok(())
}
