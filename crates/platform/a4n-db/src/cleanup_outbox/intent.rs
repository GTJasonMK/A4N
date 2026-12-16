use super::contracts::{
    CLEANUP_LEASE_SECONDS, CLEANUP_STATUS_PENDING, FILE_ARTIFACT_CLEANUP_KIND,
    FileArtifactCleanupPayload, GENERATION_ARTIFACT_UNBIND_KIND,
    GENERATION_PROVIDER_JOB_CLEANUP_KIND, GENERATION_STAGING_ARTIFACT_DELETE_KIND,
    GenerationArtifactUnbindPayload, GenerationCleanupScope, GenerationProviderJobCleanupPayload,
    GenerationStagingArtifactDeletePayload, PROJECT_DELETE_CLEANUP_KIND,
    ProjectDeletionCleanupPayload,
};
use a4n_db_models::models::task::cleanup_outbox;
use chrono::{Duration, Utc};
use sea_orm::sea_query::OnConflict;
use sea_orm::{
    ActiveValue::NotSet, ColumnTrait, ConnectionTrait, DatabaseConnection, DbErr, EntityTrait,
    QueryFilter, QuerySelect, Select, Set,
};

struct PreparedCleanupIntent {
    dedupe_key: String,
    cleanup_kind: String,
    project_id: Option<i64>,
    requested_by_user_id: Option<i64>,
    task_id: Option<String>,
    attempt: Option<i32>,
    payload_version: i32,
    payload_json: serde_json::Value,
    payload_sha256: String,
}

impl PreparedCleanupIntent {
    fn active_model(
        &self,
        now: chrono::NaiveDateTime,
        initial_delay: Duration,
    ) -> cleanup_outbox::ActiveModel {
        cleanup_outbox::ActiveModel {
            id: NotSet,
            dedupe_key: Set(self.dedupe_key.clone()),
            cleanup_kind: Set(self.cleanup_kind.clone()),
            project_id: Set(self.project_id),
            requested_by_user_id: Set(self.requested_by_user_id),
            task_id: Set(self.task_id.clone()),
            attempt: Set(self.attempt),
            payload_version: Set(self.payload_version),
            payload_json: Set(self.payload_json.clone()),
            payload_sha256: Set(self.payload_sha256.clone()),
            status: Set(CLEANUP_STATUS_PENDING.to_string()),
            attempt_count: Set(0),
            observation_count: Set(0),
            next_attempt_at: Set(now + initial_delay),
            lease_token: Set(None),
            lease_expires_at: Set(None),
            last_error: Set(None),
            outcome: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
            completed_at: Set(None),
        }
    }
}

pub async fn insert_project_deletion_cleanup_intent<C>(
    db: &C,
    dedupe_key: String,
    payload: ProjectDeletionCleanupPayload,
) -> Result<cleanup_outbox::Model, DbErr>
where
    C: ConnectionTrait,
{
    let payload = super::contracts::validated_project_deletion_cleanup_payload(
        payload.project_id,
        payload.media_paths,
    )?;
    insert_cleanup_intent(
        db,
        dedupe_key,
        PROJECT_DELETE_CLEANUP_KIND,
        Some(payload.project_id),
        None,
        None,
        None,
        serde_json::to_value(payload).map_err(|error| {
            DbErr::Custom(format!("序列化项目删除 cleanup payload 失败: {error}"))
        })?,
        Duration::zero(),
    )
    .await
}

pub async fn insert_file_artifact_cleanup_intent<C>(
    db: &C,
    dedupe_key: String,
    payload: FileArtifactCleanupPayload,
) -> Result<cleanup_outbox::Model, DbErr>
where
    C: ConnectionTrait,
{
    insert_file_artifact_cleanup(db, dedupe_key, payload, Duration::zero()).await
}

/// Register file names before opening the transaction that will publish them.
pub async fn reserve_file_artifact_cleanup(
    db: &DatabaseConnection,
    dedupe_key: String,
    payload: FileArtifactCleanupPayload,
) -> Result<i64, DbErr> {
    let record = insert_file_artifact_cleanup(
        db,
        dedupe_key,
        payload,
        Duration::seconds(CLEANUP_LEASE_SECONDS),
    )
    .await?;
    Ok(record.id)
}

/// Keep the cleanup claim behind the publication transaction, even past its first due time.
pub async fn lock_file_artifact_cleanup_reservation(
    tx: &impl crate::DbTransactionExecutor,
    id: i64,
) -> Result<(), DbErr> {
    let reserved = file_artifact_cleanup_reservations()
        .filter(cleanup_outbox::Column::Id.eq(id))
        .select_only()
        .column(cleanup_outbox::Column::Id)
        .into_tuple::<i64>()
        .one(tx)
        .await?;
    if reserved.is_none() {
        return Err(DbErr::Custom(format!("文件发布清理登记不可用: id={id}")));
    }
    Ok(())
}

pub async fn lock_file_artifact_cleanup_reservation_for_paths(
    tx: &impl crate::DbTransactionExecutor,
    dedupe_key: &str,
    payload: FileArtifactCleanupPayload,
) -> Result<(), DbErr> {
    let reservation = file_artifact_cleanup_reservations()
        .filter(cleanup_outbox::Column::DedupeKey.eq(dedupe_key))
        .one(tx)
        .await?
        .ok_or_else(|| DbErr::Custom("文件发布清理登记不可用".to_string()))?;
    if super::contracts::parse_file_artifact_cleanup_payload(&reservation)? != payload {
        return Err(DbErr::Custom(
            "文件发布清理登记与当前项目或路径不一致".to_string(),
        ));
    }
    Ok(())
}

#[inline]
fn file_artifact_cleanup_reservations() -> Select<cleanup_outbox::Entity> {
    cleanup_outbox::Entity::find()
        .filter(cleanup_outbox::Column::CleanupKind.eq(FILE_ARTIFACT_CLEANUP_KIND))
        .filter(cleanup_outbox::Column::Status.eq(CLEANUP_STATUS_PENDING))
        .filter(cleanup_outbox::Column::AttemptCount.eq(0))
        .lock_exclusive()
}

async fn insert_file_artifact_cleanup(
    db: &impl ConnectionTrait,
    dedupe_key: String,
    payload: FileArtifactCleanupPayload,
    initial_delay: Duration,
) -> Result<cleanup_outbox::Model, DbErr> {
    let payload = super::contracts::validated_file_artifact_cleanup_payload(
        payload.project_id,
        payload.paths,
    )?;
    insert_cleanup_intent(
        db,
        dedupe_key,
        FILE_ARTIFACT_CLEANUP_KIND,
        Some(payload.project_id),
        None,
        None,
        None,
        serde_json::to_value(payload).map_err(|error| {
            DbErr::Custom(format!("序列化文件 artifact cleanup payload 失败: {error}"))
        })?,
        initial_delay,
    )
    .await
}

pub async fn insert_generation_provider_job_cleanup_intent<C>(
    db: &C,
    dedupe_key: String,
    scope: &GenerationCleanupScope,
    payload: GenerationProviderJobCleanupPayload,
) -> Result<cleanup_outbox::Model, DbErr>
where
    C: ConnectionTrait,
{
    insert_generation_cleanup_intent(
        db,
        dedupe_key,
        GENERATION_PROVIDER_JOB_CLEANUP_KIND,
        scope,
        serde_json::to_value(payload).map_err(|error| {
            DbErr::Custom(format!(
                "序列化 generation provider cleanup payload 失败: {error}"
            ))
        })?,
    )
    .await
}

pub async fn insert_generation_staging_artifact_delete_intent<C>(
    db: &C,
    dedupe_key: String,
    scope: &GenerationCleanupScope,
    payload: GenerationStagingArtifactDeletePayload,
) -> Result<cleanup_outbox::Model, DbErr>
where
    C: ConnectionTrait,
{
    insert_generation_cleanup_intent(
        db,
        dedupe_key,
        GENERATION_STAGING_ARTIFACT_DELETE_KIND,
        scope,
        serde_json::to_value(payload).map_err(|error| {
            DbErr::Custom(format!(
                "序列化 generation staging cleanup payload 失败: {error}"
            ))
        })?,
    )
    .await
}

pub async fn insert_generation_artifact_unbind_intent<C>(
    db: &C,
    dedupe_key: String,
    scope: &GenerationCleanupScope,
    payload: GenerationArtifactUnbindPayload,
) -> Result<cleanup_outbox::Model, DbErr>
where
    C: ConnectionTrait,
{
    insert_generation_cleanup_intent(
        db,
        dedupe_key,
        GENERATION_ARTIFACT_UNBIND_KIND,
        scope,
        serde_json::to_value(payload).map_err(|error| {
            DbErr::Custom(format!(
                "序列化 generation artifact unbind payload 失败: {error}"
            ))
        })?,
    )
    .await
}

async fn insert_generation_cleanup_intent<C>(
    db: &C,
    dedupe_key: String,
    cleanup_kind: &str,
    scope: &GenerationCleanupScope,
    payload_json: serde_json::Value,
) -> Result<cleanup_outbox::Model, DbErr>
where
    C: ConnectionTrait,
{
    scope
        .validate()
        .map_err(|error| DbErr::Custom(error.to_string()))?;
    let attempt = i32::try_from(scope.attempt)
        .map_err(|_| DbErr::Custom("generation cleanup attempt 超出 i32 范围".to_string()))?;
    insert_cleanup_intent(
        db,
        dedupe_key,
        cleanup_kind,
        scope.project_id,
        Some(scope.requested_by_user_id),
        Some(scope.task_id.clone()),
        Some(attempt),
        payload_json,
        Duration::zero(),
    )
    .await
}

async fn insert_cleanup_intent<C>(
    db: &C,
    dedupe_key: String,
    cleanup_kind: &str,
    project_id: Option<i64>,
    requested_by_user_id: Option<i64>,
    task_id: Option<String>,
    attempt: Option<i32>,
    payload_json: serde_json::Value,
    initial_delay: Duration,
) -> Result<cleanup_outbox::Model, DbErr>
where
    C: ConnectionTrait,
{
    let spec = prepare_cleanup_intent(
        dedupe_key,
        cleanup_kind,
        project_id,
        requested_by_user_id,
        task_id,
        attempt,
        payload_json,
    )?;
    cleanup_outbox::Entity::insert(spec.active_model(Utc::now().naive_utc(), initial_delay))
        .on_conflict(
            OnConflict::column(cleanup_outbox::Column::DedupeKey)
                .do_nothing()
                .to_owned(),
        )
        .do_nothing()
        .exec_without_returning(db)
        .await?;
    let existing = cleanup_outbox::Entity::find()
        .filter(cleanup_outbox::Column::DedupeKey.eq(&spec.dedupe_key))
        .one(db)
        .await?
        .ok_or_else(|| {
            DbErr::Custom(format!(
                "cleanup outbox 插入或 dedupe 冲突后找不到记录: {}",
                spec.dedupe_key
            ))
        })?;
    validate_existing_cleanup_intent(&existing, &spec)?;
    Ok(existing)
}

fn prepare_cleanup_intent(
    dedupe_key: String,
    cleanup_kind: &str,
    project_id: Option<i64>,
    requested_by_user_id: Option<i64>,
    task_id: Option<String>,
    attempt: Option<i32>,
    payload_json: serde_json::Value,
) -> Result<PreparedCleanupIntent, DbErr> {
    let dedupe_key = dedupe_key.trim().to_string();
    if dedupe_key.is_empty() {
        return Err(DbErr::Custom(
            "cleanup outbox dedupe_key 不能为空".to_string(),
        ));
    }
    if project_id.is_some_and(|project_id| project_id <= 0) {
        return Err(DbErr::Custom(
            "cleanup outbox project_id 必须为正整数".to_string(),
        ));
    }
    let payload_version = payload_json
        .get("version")
        .and_then(serde_json::Value::as_i64)
        .and_then(|version| i32::try_from(version).ok())
        .filter(|version| *version > 0)
        .ok_or_else(|| DbErr::Custom("cleanup payload version 必须为正整数".to_string()))?;
    let payload_sha256 = crate::generation::canonical_json_sha256(&payload_json)
        .map_err(|error| DbErr::Custom(format!("cleanup payload canonical hash 失败: {error}")))?;
    Ok(PreparedCleanupIntent {
        dedupe_key,
        cleanup_kind: cleanup_kind.to_string(),
        project_id,
        requested_by_user_id,
        task_id,
        attempt,
        payload_version,
        payload_json,
        payload_sha256,
    })
}

fn validate_existing_cleanup_intent(
    existing: &cleanup_outbox::Model,
    expected: &PreparedCleanupIntent,
) -> Result<(), DbErr> {
    if existing.cleanup_kind != expected.cleanup_kind
        || existing.project_id != expected.project_id
        || existing.requested_by_user_id != expected.requested_by_user_id
        || existing.task_id != expected.task_id
        || existing.attempt != expected.attempt
        || existing.payload_version != expected.payload_version
        || existing.payload_json != expected.payload_json
        || existing.payload_sha256 != expected.payload_sha256
    {
        return Err(DbErr::Custom(format!(
            "cleanup outbox dedupe_key 已绑定其他 payload: {}",
            expected.dedupe_key
        )));
    }
    Ok(())
}
