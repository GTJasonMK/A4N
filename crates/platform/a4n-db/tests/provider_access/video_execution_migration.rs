use super::*;
use sea_orm_migration::{MigrationTrait, SchemaManager};
use serde_json::json;

async fn fixture() -> (sea_orm::DatabaseConnection, i64) {
    let db = legacy_database().await;
    let owner = user(&db, "historical-video-owner").await;
    let project = a4n_db::project::create_project_record(
        &db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: owner,
            title: "preserved creative work".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    (db, project.id)
}

async fn config(db: &sea_orm::DatabaseConnection, id: i64, is_default: bool) {
    db.execute(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "INSERT INTO video_gen_config (id, name, backend, base_url, api_key_encrypted, model,
         max_concurrent, default_width, default_height, default_duration_secs, min_duration_secs,
         max_duration_secs, duration_mode, default_fps, pricing_json, is_default, created_at, updated_at)
         VALUES ($1, $2, 'cliproxy-openai-video', 'https://original.example.test/v1', 'original-key',
         'original-model', 1, 1280, 720, 5, 1, 60, 'range', 24, '{}', $3, now(), now())",
        [id.into(), format!("video config {id}").into(), is_default.into()],
    ))
    .await
    .unwrap();
}

async fn video(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
    status: &str,
    metadata: Option<serde_json::Value>,
) -> a4n_domain::media::GeneratedVideoRecord {
    let draft = a4n_db::video::read_models::create_generated_video_record(
        db,
        a4n_domain::media::CreateGeneratedVideoRecordDraftInput {
            project_id,
            chapter_id: None,
            video_type: "reference_media_video".into(),
            workflow_mode: Some("reference_media".into()),
            prompt: "preserved creative prompt".into(),
            negative_prompt: None,
            model: "original-model".into(),
            width: 1280,
            height: 720,
            duration_secs: 5.0,
            fps: 24,
            source_video_id: None,
            source_image_id: None,
            provider_job_id: Some(format!("historical-job-{status}")),
            metadata_json: metadata,
        },
    )
    .await
    .unwrap();
    db.execute(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "UPDATE generated_video SET status = $2, file_path = 'projects/video.mp4',
         thumbnail_path = 'projects/video.png', is_favorite = true WHERE id = $1",
        [draft.id.into(), status.into()],
    ))
    .await
    .unwrap();
    a4n_db::video::read_models::generated_video_by_id(db, draft.id)
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test]
async fn terminal_videos_preserve_artifacts_without_requiring_deleted_model_configs() {
    let (db, project_id) = fixture().await;
    config(&db, 6, true).await;
    let mut before = Vec::new();
    for (status, metadata) in [
        (
            "completed",
            Some(json!({"config_id":5,"provider_response":{"original":"evidence"}})),
        ),
        ("failed", None),
        (
            "cancelled",
            Some(json!({"config_id":"historical-invalid-id"})),
        ),
    ] {
        before.push(video(&db, project_id, status, metadata).await);
    }
    a4n_migration::migrator::run_migrations(&db).await.unwrap();
    a4n_migration::migrator::run_migrations(&db).await.unwrap();
    for original in before {
        let saved = a4n_db::video::read_models::generated_video_by_id(&db, original.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(saved, original);
        assert!(
            !records::has_video_execution(&db, original.id)
                .await
                .unwrap()
        );
    }
}

#[tokio::test]
async fn resumable_videos_pin_original_models_and_credentials_instead_of_the_default() {
    let (db, project_id) = fixture().await;
    config(&db, 5, false).await;
    config(&db, 6, true).await;
    let mut before = Vec::new();
    for status in ["pending", "running", "interrupted"] {
        before.push(video(&db, project_id, status, Some(json!({"config_id":5}))).await);
    }
    a4n_migration::migrator::run_migrations(&db).await.unwrap();
    for original in before {
        let restored = records::saved_video_execution(&db, original.id)
            .await
            .unwrap();
        assert_eq!(restored["id"], 5);
        let connection_id = restored["identity"]["connection_id"].as_i64().unwrap();
        let connection = records::connection_version(&db, None, connection_id, Some(1))
            .await
            .unwrap();
        assert_eq!(
            connection.summary.base_url,
            "https://original.example.test/v1"
        );
        assert_eq!(
            CredentialCipher::from_env()
                .unwrap()
                .decrypt(
                    None,
                    connection_id,
                    1,
                    connection.credential_ciphertext.as_deref().unwrap()
                )
                .unwrap(),
            "original-key"
        );
        assert_eq!(
            records::video_execution_id_for_job(
                &db,
                Some(project_id),
                original.provider_job_id.as_deref().unwrap()
            )
            .await
            .unwrap(),
            original.id
        );
        assert_eq!(
            a4n_db::video::read_models::generated_video_by_id(&db, original.id)
                .await
                .unwrap()
                .unwrap(),
            original
        );
    }
}

#[tokio::test]
async fn unfinished_cleanup_still_requires_the_original_execution_for_terminal_videos() {
    use a4n_db::cleanup_outbox::{
        GenerationCleanupScope, GenerationProviderJobCleanupOperation,
        GenerationProviderJobCleanupPayload, insert_generation_provider_job_cleanup_intent,
    };
    let (db, project_id) = fixture().await;
    config(&db, 6, true).await;
    let original = video(&db, project_id, "completed", Some(json!({"config_id":5}))).await;
    let owner = user(&db, "cleanup-requester").await;
    let cleanup = insert_generation_provider_job_cleanup_intent(
        &db,
        "historical-video-delete".into(),
        &GenerationCleanupScope {
            requested_by_user_id: owner,
            project_id: Some(project_id),
            task_id: uuid::Uuid::new_v4().to_string(),
            attempt: 1,
        },
        GenerationProviderJobCleanupPayload::new(
            GenerationProviderJobCleanupOperation::Delete,
            "cliproxy-openai-video".into(),
            original.provider_job_id.clone().unwrap(),
            "0".repeat(64),
        )
        .unwrap(),
    )
    .await
    .unwrap();
    for status in ["pending", "running", "failed"] {
        db.execute(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE project_cleanup_outbox SET status = $2 WHERE id = $1",
            [cleanup.id.into(), status.into()],
        ))
        .await
        .unwrap();
        let transaction = db.begin().await.unwrap();
        let error = a4n_migration::migrations::model_provider_access::Migration
            .up(&SchemaManager::new(&transaction))
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&format!("视频 #{}", original.id)),
            "{error}"
        );
        assert!(error.to_string().contains("原配置 #5"), "{error}");
        transaction.rollback().await.unwrap();
    }
    db.execute(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "UPDATE project_cleanup_outbox SET status = 'completed' WHERE id = $1",
        [cleanup.id.into()],
    ))
    .await
    .unwrap();
    let transaction = db.begin().await.unwrap();
    a4n_migration::migrations::model_provider_access::Migration
        .up(&SchemaManager::new(&transaction))
        .await
        .unwrap();
    assert!(
        !records::has_video_execution(&transaction, original.id)
            .await
            .unwrap()
    );
    transaction.rollback().await.unwrap();
    db.execute(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "UPDATE project_cleanup_outbox SET status = 'pending' WHERE id = $1",
        [cleanup.id.into()],
    ))
    .await
    .unwrap();
    config(&db, 5, false).await;
    a4n_migration::migrator::run_migrations(&db).await.unwrap();
    assert!(
        records::has_video_execution(&db, original.id)
            .await
            .unwrap()
    );
}
