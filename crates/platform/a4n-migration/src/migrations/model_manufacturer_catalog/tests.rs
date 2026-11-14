use super::*;
use sea_orm::TransactionTrait;

#[tokio::test]
async fn reclassifies_models_and_splits_credentials_without_changing_addresses_or_defaults() {
    let db = crate::test_support::connect_test_database().await;
    let cipher = CredentialCipher::from_env().unwrap();
    let owner = a4n_db::auth::create_user_summary(
        &db,
        "manufacturer-owner",
        "owner@example.invalid",
        "Fixture-password-123!",
        "user",
    )
    .await
    .unwrap()
    .id;
    let transaction = db.begin().await.unwrap();
    let connection = records::allocate_connection_id(&transaction).await.unwrap();
    records::insert_connection(
        &transaction,
        records::ConnectionWrite {
            id: connection,
            owner_user_id: Some(owner),
            provider_id: "cliproxy",
            name: "one proxy for several manufacturers",
            base_url: "https://proxy.example.test/v1",
            credential_ciphertext: Some(
                cipher
                    .encrypt(Some(owner), connection, 1, "original-key")
                    .unwrap(),
            ),
            version: 1,
        },
    )
    .await
    .unwrap();
    records::update_connection(
        &transaction,
        records::ConnectionWrite {
            id: connection,
            owner_user_id: Some(owner),
            provider_id: "cliproxy",
            name: "one proxy for several manufacturers",
            base_url: "https://new-proxy.example.test/v1",
            credential_ciphertext: Some(
                cipher
                    .encrypt(Some(owner), connection, 2, "latest-key")
                    .unwrap(),
            ),
            version: 2,
        },
        1,
    )
    .await
    .unwrap();
    for (id, model, name, is_default) in [
        (101, "gpt-image-2.6-sunburst", "OpenAI through proxy", false),
        (
            102,
            "grok-imagine-image-2.0",
            "Grok through same proxy",
            false,
        ),
    ] {
        transaction.execute(sql("INSERT INTO image_gen_config (id,owner_user_id,provider_id,service_id,connection_id,config_revision,name,backend,model,max_concurrent,supported_sizes_json,pricing_json,is_default,created_at,updated_at)
            VALUES ($1,$2,'cliproxy','image',$3,1,$4,'cliproxy-image',$5,1,'[{\"width\":1024,\"height\":1024}]','{}',$6,now(),now())",
            [id.into(),owner.into(),connection.into(),name.into(),model.into(),is_default.into()])).await.unwrap();
    }
    transaction.execute(sql("INSERT INTO account_model_selection (owner_user_id,modality,config_id,source) VALUES ($1,'image',101,'personal')",[owner.into()])).await.unwrap();
    let system_connection = records::allocate_connection_id(&transaction).await.unwrap();
    let existing_target = records::allocate_connection_id(&transaction).await.unwrap();
    records::insert_connection(
        &transaction,
        records::ConnectionWrite {
            id: existing_target,
            owner_user_id: Some(owner),
            provider_id: "openai",
            name: "one proxy for several manufacturers",
            base_url: "https://existing.example.test/v1",
            credential_ciphertext: Some(
                cipher
                    .encrypt(Some(owner), existing_target, 1, "existing-key")
                    .unwrap(),
            ),
            version: 1,
        },
    )
    .await
    .unwrap();
    records::insert_connection(
        &transaction,
        records::ConnectionWrite {
            id: system_connection,
            owner_user_id: None,
            provider_id: "cliproxy",
            name: "system image proxy",
            base_url: "https://system.example.test/v1",
            credential_ciphertext: Some(
                cipher
                    .encrypt(None, system_connection, 1, "system-key")
                    .unwrap(),
            ),
            version: 1,
        },
    )
    .await
    .unwrap();
    transaction.execute(sql("INSERT INTO image_gen_config (id,provider_id,service_id,connection_id,config_revision,name,backend,model,max_concurrent,supported_sizes_json,pricing_json,is_default,created_at,updated_at)
        VALUES (103,'cliproxy','image',$1,1,'system image template','cliproxy-image','gpt-image-2.6-sunburst',1,'[{\"width\":1024,\"height\":1024}]','{}',true,now(),now())",[system_connection.into()])).await.unwrap();
    transaction.execute(sql("INSERT INTO account_template_connection (owner_user_id,modality,connection_id) VALUES ($1,'image',$2)",[owner.into(),connection.into()])).await.unwrap();
    transaction.commit().await.unwrap();
    let transaction = db.begin().await.unwrap();
    Migration
        .up(&SchemaManager::new(&transaction))
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let mut migrated_ids = Vec::new();
    for (id, maker) in [(101, "openai"), (102, "grok")] {
        let model = records::model_record(&db, Some(owner), ModelModality::Image, id)
            .await
            .unwrap();
        assert_eq!(model.record.access().provider_id, maker);
        let binding = model.record.access().binding();
        let new_id = binding.connection_id.unwrap();
        assert_ne!(new_id, connection);
        migrated_ids.push(new_id);
        for (version, address, key) in [
            (1, "https://proxy.example.test/v1", "original-key"),
            (2, "https://new-proxy.example.test/v1", "latest-key"),
        ] {
            let saved = records::connection_version(&db, Some(owner), new_id, Some(version))
                .await
                .unwrap();
            assert_eq!(saved.summary.base_url, address);
            assert_eq!(saved.summary.provider_id, maker);
            assert_eq!(
                cipher
                    .decrypt(
                        Some(owner),
                        new_id,
                        version,
                        saved.credential_ciphertext.as_deref().unwrap()
                    )
                    .unwrap(),
                key
            );
            assert!(
                records::connection_version(&db, None, new_id, Some(version))
                    .await
                    .is_err()
            );
        }
        let service = records::provider_by_id(&db, maker)
            .await
            .unwrap()
            .service(&binding.service_id)
            .unwrap()
            .clone();
        assert_eq!(
            service.adapter,
            a4n_domain::provider_access::ModelAdapter::CliproxyImage
        );
    }
    assert_ne!(migrated_ids[0], migrated_ids[1]);
    let preserved_target = records::connection_version(&db, Some(owner), existing_target, Some(1))
        .await
        .unwrap();
    assert_eq!(
        preserved_target.summary.base_url,
        "https://existing.example.test/v1"
    );
    assert_eq!(
        cipher
            .decrypt(
                Some(owner),
                existing_target,
                1,
                preserved_target.credential_ciphertext.as_deref().unwrap()
            )
            .unwrap(),
        "existing-key"
    );
    assert_eq!(
        records::connection_version(&db, Some(owner), migrated_ids[1], None)
            .await
            .unwrap()
            .summary
            .name,
        "one proxy for several manufacturers"
    );
    let template = db.query_one(sql("SELECT connection_id FROM account_template_connection WHERE owner_user_id=$1 AND modality='image'",[owner.into()])).await.unwrap().unwrap();
    assert_eq!(
        template.try_get::<i64>("", "connection_id").unwrap(),
        migrated_ids[0]
    );
    let selected = db.query_one(sql("SELECT config_id FROM account_model_selection WHERE owner_user_id=$1 AND modality='image'",[owner.into()])).await.unwrap().unwrap();
    assert_eq!(selected.try_get::<i64>("", "config_id").unwrap(), 101);
    assert!(
        records::connection_version(&db, Some(owner), connection, None)
            .await
            .is_err()
    );
    let before = db
        .query_all(sql(
            "SELECT id,provider_id,connection_id,config_revision FROM image_gen_config ORDER BY id",
            [],
        ))
        .await
        .unwrap()
        .into_iter()
        .map(|row| {
            (
                row.try_get::<i64>("", "id").unwrap(),
                row.try_get::<String>("", "provider_id").unwrap(),
                row.try_get::<Option<i64>>("", "connection_id").unwrap(),
                row.try_get::<i64>("", "config_revision").unwrap(),
            )
        })
        .collect::<Vec<_>>();
    let transaction = db.begin().await.unwrap();
    Migration
        .up(&SchemaManager::new(&transaction))
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let after = db
        .query_all(sql(
            "SELECT id,provider_id,connection_id,config_revision FROM image_gen_config ORDER BY id",
            [],
        ))
        .await
        .unwrap()
        .into_iter()
        .map(|row| {
            (
                row.try_get::<i64>("", "id").unwrap(),
                row.try_get::<String>("", "provider_id").unwrap(),
                row.try_get::<Option<i64>>("", "connection_id").unwrap(),
                row.try_get::<i64>("", "config_revision").unwrap(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(before, after);
}

#[tokio::test]
async fn changed_addresses_never_determine_the_model_manufacturer() {
    assert_eq!(
        manufacturer_for_model(ModelModality::Video, "sd-2-fast"),
        Some("doubao")
    );
    assert_eq!(
        manufacturer_for_model(ModelModality::Image, "z-image-turbo"),
        Some("qwen")
    );
    let providers = builtin_providers();
    for id in [
        "cliproxy",
        "newapi",
        "seedance",
        "siliconflow",
        "ollama",
        "comfyui",
        "fastembed",
        "local-hash",
        "google-vertex",
    ] {
        assert!(!providers.iter().any(|provider| provider.id == id));
    }
    for provider in providers {
        provider.validate().unwrap();
    }
}

#[tokio::test]
async fn reclassified_video_jobs_keep_the_original_credential_version_and_request_model() {
    let db = crate::test_support::connect_test_database().await;
    let owner = a4n_db::auth::create_user_summary(
        &db,
        "video-owner",
        "video@example.invalid",
        "Fixture-password-123!",
        "user",
    )
    .await
    .unwrap()
    .id;
    let project = a4n_db::project::create_project_record(
        &db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: owner,
            title: "preserved video project".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let cipher = CredentialCipher::from_env().unwrap();
    let transaction = db.begin().await.unwrap();
    let previous = records::allocate_connection_id(&transaction).await.unwrap();
    records::insert_connection(
        &transaction,
        records::ConnectionWrite {
            id: previous,
            owner_user_id: Some(owner),
            provider_id: "cliproxy",
            name: "video proxy",
            base_url: "https://original.example.test/v1",
            credential_ciphertext: Some(
                cipher
                    .encrypt(Some(owner), previous, 1, "original-video-key")
                    .unwrap(),
            ),
            version: 1,
        },
    )
    .await
    .unwrap();
    records::update_connection(
        &transaction,
        records::ConnectionWrite {
            id: previous,
            owner_user_id: Some(owner),
            provider_id: "cliproxy",
            name: "video proxy",
            base_url: "https://changed.example.test/v1",
            credential_ciphertext: Some(
                cipher
                    .encrypt(Some(owner), previous, 2, "new-video-key")
                    .unwrap(),
            ),
            version: 2,
        },
        1,
    )
    .await
    .unwrap();
    transaction.execute(sql("INSERT INTO video_gen_config (id,owner_user_id,provider_id,service_id,connection_id,config_revision,name,backend,model,max_concurrent,default_width,default_height,default_duration_secs,min_duration_secs,max_duration_secs,duration_mode,default_fps,pricing_json,is_default,created_at,updated_at)
        VALUES (201,$1,'cliproxy','video',$2,1,'Grok over proxy','cliproxy-openai-video','grok-imagine-video-1.5',1,1280,720,5,1,15,'range',24,'{}',false,now(),now())",[owner.into(),previous.into()])).await.unwrap();
    transaction.commit().await.unwrap();
    let a4n_domain::config::ModelConfigRecord::Video(mut record) =
        records::model_record(&db, Some(owner), ModelModality::Video, 201)
            .await
            .unwrap()
            .record
    else {
        panic!("video record expected")
    };
    let bound = a4n_config_read_core::provider_access::resolve_model_binding(
        &db,
        Some(owner),
        &record.access.binding(),
        ModelModality::Video,
        1,
        true,
    )
    .await
    .unwrap();
    record.base_url = bound.base_url;
    record.api_key_encrypted = bound.api_key;
    let mut config = a4n_config_read_core::video_provider_config(record, bound.identity).unwrap();
    config.identity.connection_version = Some(1);
    let video = a4n_db::video::read_models::create_generated_video_record(
        &db,
        a4n_domain::media::CreateGeneratedVideoRecordDraftInput {
            project_id: project.id,
            chapter_id: None,
            video_type: "reference_media_video".into(),
            workflow_mode: Some("reference_media".into()),
            prompt: "preserved creative video prompt".into(),
            negative_prompt: None,
            model: config.model.clone(),
            width: 1280,
            height: 720,
            duration_secs: 5.0,
            fps: 24,
            source_video_id: None,
            source_image_id: None,
            provider_job_id: Some("pinned-original-job".into()),
            metadata_json: None,
        },
    )
    .await
    .unwrap();
    a4n_config_read_core::provider_access::save_video_execution(&db, video.id, &config)
        .await
        .unwrap();
    db.execute(sql("UPDATE video_provider_execution SET provider_job_id='pinned-original-job' WHERE video_id=$1",[video.id.into()])).await.unwrap();
    let transaction = db.begin().await.unwrap();
    Migration
        .up(&SchemaManager::new(&transaction))
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let restored = a4n_config_read_core::provider_access::restore_video_execution(&db, video.id)
        .await
        .unwrap();
    assert_eq!(restored.identity.provider_id, "grok");
    assert_eq!(restored.model, "grok-imagine-video-1.5");
    assert_eq!(restored.backend, "cliproxy-openai-video");
    assert_eq!(restored.identity.connection_version, Some(1));
    assert_eq!(restored.api_key.as_deref(), Some("original-video-key"));
    assert_eq!(
        restored.base_url.as_deref(),
        Some("https://original.example.test/v1")
    );
    assert_eq!(
        records::video_execution_id_for_job(&db, Some(project.id), "pinned-original-job")
            .await
            .unwrap(),
        video.id
    );
    assert_eq!(
        a4n_db::video::read_models::generated_video_by_id(&db, video.id)
            .await
            .unwrap()
            .unwrap(),
        video
    );
    let model = records::model_record(&db, Some(owner), ModelModality::Video, 201)
        .await
        .unwrap();
    assert_eq!(
        model.record.access().connection_id,
        restored.identity.connection_id
    );
    let latest = records::connection_version(
        &db,
        Some(owner),
        restored.identity.connection_id.unwrap(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(latest.summary.revision, 2);
    assert_eq!(latest.summary.base_url, "https://changed.example.test/v1");
}

#[tokio::test]
async fn damaged_credentials_leave_all_original_bindings_in_the_transaction() {
    let db = crate::test_support::connect_test_database().await;
    let transaction = db.begin().await.unwrap();
    let id = records::allocate_connection_id(&transaction).await.unwrap();
    records::insert_connection(
        &transaction,
        records::ConnectionWrite {
            id,
            owner_user_id: None,
            provider_id: "cliproxy",
            name: "damaged credential",
            base_url: "https://proxy.example.test/v1",
            credential_ciphertext: Some(vec![1, 2, 3]),
            version: 1,
        },
    )
    .await
    .unwrap();
    transaction.execute(sql("INSERT INTO image_gen_config (id,provider_id,service_id,connection_id,config_revision,name,backend,model,max_concurrent,supported_sizes_json,pricing_json,is_default,created_at,updated_at)
        VALUES (301,'cliproxy','image',$1,1,'preserved model','cliproxy-image','grok-imagine-image-2.0',1,'[{\"width\":1024,\"height\":1024}]','{}',true,now(),now())",[id.into()])).await.unwrap();
    transaction.commit().await.unwrap();
    let before = records::list_connections(&db, None).await.unwrap();
    let transaction = db.begin().await.unwrap();
    assert!(
        Migration
            .up(&SchemaManager::new(&transaction))
            .await
            .is_err()
    );
    transaction.rollback().await.unwrap();
    assert_eq!(records::list_connections(&db, None).await.unwrap(), before);
    let record = records::model_record(&db, None, ModelModality::Image, 301)
        .await
        .unwrap();
    assert_eq!(record.record.access().provider_id, "cliproxy");
    assert_eq!(record.record.access().connection_id, Some(id));
}
