use a4n_config::provider_credentials::CredentialCipher;
use a4n_db::config::provider_access::{self as records, ConnectionWrite};
use a4n_domain::provider_access::{ModelProvider, builtin_providers};
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};

#[path = "provider_access/connection_deletion.rs"]
mod connection_deletion;
#[path = "provider_access/video_execution_migration.rs"]
mod video_execution_migration;

async fn user(db: &sea_orm::DatabaseConnection, name: &str) -> i64 {
    a4n_db::auth::create_user_summary(
        db,
        name,
        &format!("{name}@example.test"),
        "Provider-test-password-42!",
        "user",
    )
    .await
    .unwrap()
    .id
}

fn new_provider() -> ModelProvider {
    let mut provider = builtin_providers()
        .into_iter()
        .find(|provider| provider.id == "openai")
        .unwrap();
    provider.id = "another-vendor".into();
    provider.name = "另一家兼容服务".into();
    provider
}

async fn legacy_database() -> sea_orm::DatabaseConnection {
    use a4n_migration::migrator::Migrator;
    use sea_orm_migration::MigratorTrait;

    let db = a4n_migration::test_support::connect_unmigrated_test_database().await;
    let steps = Migrator::migrations()
        .iter()
        .position(|migration| migration.name() == "model_provider_access")
        .expect("provider access migration must be registered");
    Migrator::up(&db, Some(steps as u32)).await.unwrap();
    db
}

#[tokio::test]
async fn providers_can_be_added_and_updated_without_changing_protocol_code() {
    let db = a4n_migration::test_support::connect_test_database().await;
    let provider = new_provider();
    let transaction = db.begin().await.unwrap();
    records::insert_provider(&transaction, &provider)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let mut changed = records::provider_by_id(&db, &provider.id).await.unwrap();
    changed.name = "修改后的名称".into();
    changed.enabled = false;
    let transaction = db.begin().await.unwrap();
    let changed = records::update_provider(&transaction, &changed)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    assert_eq!(changed.revision, 2);
    assert!(!changed.enabled);
    let transaction = db.begin().await.unwrap();
    assert!(
        records::update_provider(&transaction, &provider)
            .await
            .is_err()
    );
    transaction.rollback().await.unwrap();
    assert_eq!(
        records::provider_by_id(&db, &provider.id).await.unwrap(),
        changed
    );
    assert!(
        records::delete_provider(&db, &provider.id, 1)
            .await
            .is_err()
    );
    records::delete_provider(&db, &provider.id, 2)
        .await
        .unwrap();
    assert!(records::provider_by_id(&db, &provider.id).await.is_err());
}

#[tokio::test]
async fn connection_revisions_are_private_and_keep_previous_task_credentials() {
    let db = a4n_migration::test_support::connect_test_database().await;
    let owner = Some(user(&db, "connection-owner").await);
    let other = Some(user(&db, "connection-other").await);
    let cipher = CredentialCipher::from_env().unwrap();
    let transaction = db.begin().await.unwrap();
    let id = records::allocate_connection_id(&transaction).await.unwrap();
    records::insert_connection(
        &transaction,
        ConnectionWrite {
            id,
            owner_user_id: owner,
            provider_id: "openai",
            name: "我的连接",
            base_url: "https://old.example.test/v1",
            credential_ciphertext: Some(cipher.encrypt(owner, id, 1, "old-test-key").unwrap()),
            version: 1,
        },
    )
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    assert!(
        records::connection_version(&db, other, id, None)
            .await
            .is_err()
    );
    assert!(
        records::connection_version(&db, None, id, None)
            .await
            .is_err()
    );
    assert!(
        records::list_connections(&db, other)
            .await
            .unwrap()
            .is_empty()
    );
    let summary = records::list_connections(&db, owner)
        .await
        .unwrap()
        .pop()
        .unwrap();
    assert!(summary.has_api_key);
    let summary_json = serde_json::to_string(&summary).unwrap();
    assert!(!summary_json.contains("old-test-key"));

    let transaction = db.begin().await.unwrap();
    records::update_connection(
        &transaction,
        ConnectionWrite {
            id,
            owner_user_id: owner,
            provider_id: "openai",
            name: "我的连接",
            base_url: "https://new.example.test/v1",
            credential_ciphertext: Some(cipher.encrypt(owner, id, 2, "new-test-key").unwrap()),
            version: 2,
        },
        1,
    )
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    let previous = records::connection_version(&db, owner, id, Some(1))
        .await
        .unwrap();
    let current = records::connection_version(&db, owner, id, None)
        .await
        .unwrap();
    assert_eq!(previous.summary.base_url, "https://old.example.test/v1");
    assert_eq!(current.summary.base_url, "https://new.example.test/v1");
    assert_eq!(
        cipher
            .decrypt(
                owner,
                id,
                1,
                previous.credential_ciphertext.as_deref().unwrap()
            )
            .unwrap(),
        "old-test-key"
    );
    assert_eq!(
        cipher
            .decrypt(
                owner,
                id,
                2,
                current.credential_ciphertext.as_deref().unwrap()
            )
            .unwrap(),
        "new-test-key"
    );
    for (caller, revision) in [(other, 2), (owner, 1)] {
        let transaction = db.begin().await.unwrap();
        assert!(
            records::delete_connection(&transaction, caller, id, revision)
                .await
                .is_err()
        );
        transaction.commit().await.unwrap();
    }
    let transaction = db.begin().await.unwrap();
    records::delete_connection(&transaction, owner, id, 2)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
}

#[tokio::test]
async fn migrating_a_saved_secret_encrypts_it_and_preserves_config_identity() {
    use sea_orm_migration::{MigrationTrait, SchemaManager};

    let db = legacy_database().await;
    let row = db.query_one(Statement::from_sql_and_values(DbBackend::Postgres,
        "INSERT INTO llm_config (name, provider, base_url, api_key_encrypted, model, max_concurrent,
         timeout_secs, max_context_tokens, max_output_tokens, agent_protocol, pricing_json, is_default, created_at, updated_at)
         VALUES ('legacy', 'openai-responses', 'https://legacy.example.test/v1', $1, 'legacy-model',
         1, 30, 8192, 2048, 'native_tool_calling', '{}', true, now(), now()) RETURNING id",
        ["legacy-test-provider-key".into()],
    )).await.unwrap().unwrap();
    let id: i64 = row.try_get("", "id").unwrap();
    let transaction = db.begin().await.unwrap();
    a4n_migration::migrations::model_provider_access::Migration
        .up(&SchemaManager::new(&transaction))
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let row = db.query_one(Statement::from_sql_and_values(DbBackend::Postgres,
        "SELECT id, provider_id, service_id, connection_id, api_key_encrypted, is_default FROM llm_config WHERE id = $1", [id.into()],
    )).await.unwrap().unwrap();
    assert_eq!(row.try_get::<String>("", "provider_id").unwrap(), "openai");
    assert_eq!(
        row.try_get::<String>("", "service_id").unwrap(),
        "responses"
    );
    assert_eq!(
        row.try_get::<Option<String>>("", "api_key_encrypted")
            .unwrap(),
        None
    );
    assert!(row.try_get::<bool>("", "is_default").unwrap());
    let connection = row.try_get::<i64>("", "connection_id").unwrap();
    let record = records::connection_version(&db, None, connection, Some(1))
        .await
        .unwrap();
    assert_eq!(
        CredentialCipher::from_env()
            .unwrap()
            .decrypt(
                None,
                connection,
                1,
                record.credential_ciphertext.as_deref().unwrap()
            )
            .unwrap(),
        "legacy-test-provider-key"
    );
}

#[tokio::test]
async fn deleted_video_releases_connection_only_after_remote_cleanup_completes() {
    use a4n_db::cleanup_outbox::{
        GenerationCleanupScope, GenerationProviderJobCleanupOperation,
        GenerationProviderJobCleanupPayload, insert_generation_provider_job_cleanup_intent,
    };
    let db = a4n_migration::test_support::connect_test_database().await;
    let owner = user(&db, "cleanup-owner").await;
    let project = a4n_db::project::create_project_record(
        &db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: owner,
            title: "deleted video cleanup".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let transaction = db.begin().await.unwrap();
    let id = records::allocate_connection_id(&transaction).await.unwrap();
    records::insert_connection(
        &transaction,
        ConnectionWrite {
            id,
            owner_user_id: Some(owner),
            provider_id: "custom",
            name: "cleanup connection",
            base_url: "https://cleanup.example.test/v1",
            credential_ciphertext: None,
            version: 1,
        },
    )
    .await
    .unwrap();
    transaction.execute(Statement::from_sql_and_values(DbBackend::Postgres,
        "INSERT INTO video_provider_execution (video_id, project_id, owner_user_id, connection_id, connection_version, config_json, provider_job_id) VALUES (123456, $1, $2, $3, 1, '{}', 'retained-job')",
        [project.id.into(), owner.into(), id.into()],
    )).await.unwrap();
    let cleanup = insert_generation_provider_job_cleanup_intent(
        &transaction,
        "retained-job-cleanup".into(),
        &GenerationCleanupScope {
            requested_by_user_id: owner,
            project_id: Some(project.id),
            task_id: uuid::Uuid::new_v4().to_string(),
            attempt: 1,
        },
        GenerationProviderJobCleanupPayload::new(
            GenerationProviderJobCleanupOperation::Cancel,
            "video".into(),
            "retained-job".into(),
            "0".repeat(64),
        )
        .unwrap(),
    )
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    for status in ["pending", "failed"] {
        db.execute(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE project_cleanup_outbox SET status = $2 WHERE id = $1",
            [cleanup.id.into(), status.into()],
        ))
        .await
        .unwrap();
        let transaction = db.begin().await.unwrap();
        let error = records::delete_connection(&transaction, Some(owner), id, 1)
            .await
            .unwrap_err();
        assert!(
            matches!(error, a4n_error::AppError::InvalidArgument(ref message) if message.contains("远程清理任务")),
            "{error}"
        );
        transaction.rollback().await.unwrap();
        assert!(
            records::connection_version(&db, Some(owner), id, Some(1))
                .await
                .is_ok()
        );
    }
    db.execute(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "UPDATE project_cleanup_outbox SET status = 'completed' WHERE id = $1",
        [cleanup.id.into()],
    ))
    .await
    .unwrap();
    let transaction = db.begin().await.unwrap();
    assert!(matches!(
        records::delete_connection(&transaction, Some(owner), id, 0).await,
        Err(a4n_error::AppError::InvalidState { .. })
    ));
    transaction.commit().await.unwrap();
    assert!(
        records::saved_video_execution(&db, 123456).await.is_ok(),
        "stale delete must not prune credential references"
    );
    let transaction = db.begin().await.unwrap();
    records::delete_connection(&transaction, Some(owner), id, 1)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    assert!(records::saved_video_execution(&db, 123456).await.is_err());
    assert!(
        records::connection_version(&db, Some(owner), id, Some(1))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn migration_preserves_old_data_when_video_execution_cannot_be_identified() {
    use sea_orm_migration::{MigrationTrait, SchemaManager};
    let db = legacy_database().await;
    db.execute_unprepared("INSERT INTO video_gen_config (name, backend, base_url, api_key_encrypted, model, max_concurrent, default_width, default_height, default_duration_secs, min_duration_secs, max_duration_secs, duration_mode, supported_durations_json, default_fps, pricing_json, is_default, created_at, updated_at) VALUES ('legacy-video', 'openai-compatible-video', 'https://legacy-video.example.test/v1', 'legacy-video-key', 'video-model', 1, 1280, 720, 5, 1, 60, 'range', NULL, 24, '{}', true, now(), now())").await.unwrap();
    let owner = user(&db, "legacy-video-owner").await;
    let project = a4n_db::project::create_project_record(
        &db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: owner,
            title: "legacy creative work".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let video = a4n_db::video::read_models::create_generated_video_record(
        &db,
        a4n_domain::media::CreateGeneratedVideoRecordDraftInput {
            project_id: project.id,
            chapter_id: None,
            video_type: "reference_media_video".into(),
            workflow_mode: Some("reference_media".into()),
            prompt: "preserved creative prompt".into(),
            negative_prompt: None,
            model: "video-model".into(),
            width: 1280,
            height: 720,
            duration_secs: 5.0,
            fps: 24,
            source_video_id: None,
            source_image_id: None,
            provider_job_id: Some("legacy-provider-job".into()),
            metadata_json: None,
        },
    )
    .await
    .unwrap();
    let transaction = db.begin().await.unwrap();
    let error = a4n_migration::migrations::model_provider_access::Migration
        .up(&SchemaManager::new(&transaction))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("不能使用当前默认配置推断"));
    transaction.rollback().await.unwrap();
    let preserved = a4n_db::video::read_models::generated_video_by_id(&db, video.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(preserved.prompt, "preserved creative prompt");
    assert_eq!(
        preserved.provider_job_id.as_deref(),
        Some("legacy-provider-job")
    );
    let row = db
        .query_one(Statement::from_string(
            DbBackend::Postgres,
            "SELECT api_key_encrypted FROM video_gen_config WHERE name = 'legacy-video'"
                .to_string(),
        ))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        row.try_get::<String>("", "api_key_encrypted").unwrap(),
        "legacy-video-key"
    );
}
