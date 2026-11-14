use std::sync::Arc;

use a4n_api_contract::config::{
    ConfigMutationApplicationPort, ConfigReadApplicationPort, CreateLlmInput, UpdateModelInput,
};
use a4n_api_contract::provider_catalog::{
    ConfigScope, CreateProviderConnection, CredentialChange, DeleteProviderConnection,
    ModelConfigBinding, UpdateProviderConnection,
};
use a4n_config_read_worker::ConfigReadWorker;
use a4n_config_read_worker_client::ConfigReadWorkerClient;

async fn user(db: &a4n_db::DatabaseConnection, name: &str, role: &str) -> i64 {
    a4n_db::auth::create_user_summary(
        db,
        name,
        &format!("{name}@example.test"),
        "Provider-test-password-42!",
        role,
    )
    .await
    .unwrap()
    .id
}

fn model(name: &str, connection_id: i64) -> CreateLlmInput {
    CreateLlmInput {
        name: name.into(),
        model: "gpt-6-luna".into(),
        binding: ModelConfigBinding {
            provider_id: "openai".into(),
            service_id: "chat".into(),
            connection_id: Some(connection_id),
            scope: ConfigScope::Personal,
        },
        max_concurrent: 2,
        timeout_secs: 30,
        max_context_tokens: 8192,
        max_output_tokens: 2048,
        agent_protocol: "native_tool_calling".into(),
        extra_body_json: None,
        pricing: Default::default(),
    }
}

#[tokio::test]
async fn worker_enforces_account_ownership_revisions_defaults_and_provider_disabling() {
    let db = Arc::new(a4n_migration::test_support::connect_test_database().await);
    let admin = user(&db, "provider-admin", "admin").await;
    let first = user(&db, "provider-first", "user").await;
    let second = user(&db, "provider-second", "user").await;
    let token = uuid::Uuid::new_v4().to_string();
    let worker = ConfigReadWorker::new(
        a4n_db::DbHandle::new(Arc::clone(&db)),
        "config-read-worker",
        &token,
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, worker.router()).await.unwrap();
    });
    let client = ConfigReadWorkerClient::new(format!("http://{address}"), Some(token));

    let catalog = client.provider_catalog(first).await.unwrap();
    assert!(
        catalog
            .providers
            .iter()
            .all(|provider| a4n_domain::provider_access::is_model_manufacturer(&provider.id))
    );
    assert!(
        client
            .create_provider_connection(
                first,
                CreateProviderConnection {
                    provider_id: "cliproxy".into(),
                    name: "not a manufacturer".into(),
                    base_url: "https://proxy.example.test/v1".into(),
                    api_key: Some("synthetic-key".into()),
                    scope: ConfigScope::Personal,
                }
            )
            .await
            .is_err()
    );

    let mut provider = client
        .provider_catalog(first)
        .await
        .unwrap()
        .providers
        .into_iter()
        .find(|provider| provider.id == "openai")
        .unwrap();
    provider.name = "不可由普通用户修改".into();
    assert!(
        client
            .update_model_provider(first, provider.clone())
            .await
            .is_err()
    );
    let create_connection = |scope| CreateProviderConnection {
        provider_id: "openai".into(),
        name: "同名连接".into(),
        base_url: "https://provider.example.test/v1".into(),
        api_key: Some("synthetic-worker-key".into()),
        scope,
    };
    assert!(
        client
            .create_provider_connection(first, create_connection(ConfigScope::System))
            .await
            .is_err()
    );
    let first_connection = client
        .create_provider_connection(first, create_connection(ConfigScope::Personal))
        .await
        .unwrap();
    assert!(
        client
            .create_provider_connection(first, create_connection(ConfigScope::Personal))
            .await
            .is_err()
    );
    let second_connection = client
        .create_provider_connection(second, create_connection(ConfigScope::Personal))
        .await
        .unwrap();
    assert_eq!(
        client
            .provider_connections(first, ConfigScope::Personal)
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        client
            .provider_connections(second, ConfigScope::Personal)
            .await
            .unwrap()[0]
            .id,
        second_connection.id
    );
    assert!(
        client
            .provider_connections(first, ConfigScope::System)
            .await
            .is_err()
    );
    let system_connection = client
        .create_provider_connection(admin, create_connection(ConfigScope::System))
        .await
        .unwrap();
    assert_eq!(
        client
            .provider_connections(admin, ConfigScope::System)
            .await
            .unwrap()[0]
            .id,
        system_connection.id
    );

    let first_model = client
        .create_llm(first, model("同名模型", first_connection.id))
        .await
        .unwrap();
    let second_model = client
        .create_llm(second, model("同名模型", second_connection.id))
        .await
        .unwrap();
    assert_ne!(first_model.id, second_model.id);
    assert!(client.list_llm(first, ConfigScope::System).await.is_err());
    assert!(first_model.is_default && second_model.is_default);
    assert!(first_model.has_api_key);
    let serialized = serde_json::to_string(&first_model).unwrap();
    assert!(!serialized.contains("synthetic-worker-key"));
    assert_eq!(
        client.list_llm(first, ConfigScope::Personal).await.unwrap()[0].id,
        first_model.id
    );
    assert!(
        client
            .update_llm(
                second,
                first_model.id,
                UpdateModelInput {
                    expected_revision: first_model.revision,
                    config: model("越权修改", second_connection.id)
                }
            )
            .await
            .is_err()
    );
    assert!(
        client
            .create_llm(second, model("越权连接", first_connection.id))
            .await
            .is_err()
    );

    let another = client
        .create_llm(first, model("另一模型", first_connection.id))
        .await
        .unwrap();
    assert!(!another.is_default);
    assert!(
        client
            .delete_llm(first, first_model.id, ConfigScope::Personal)
            .await
            .is_err()
    );
    client
        .set_default_llm(first, another.id, ConfigScope::Personal)
        .await
        .unwrap();
    assert!(
        client
            .list_llm(second, ConfigScope::Personal)
            .await
            .unwrap()[0]
            .is_default
    );
    let changed = client
        .update_llm(
            first,
            another.id,
            UpdateModelInput {
                expected_revision: another.revision,
                config: model("更新模型", first_connection.id),
            },
        )
        .await
        .unwrap();
    assert_eq!(changed.revision, another.revision + 1);
    assert!(changed.is_default);
    assert!(
        client
            .update_llm(
                first,
                another.id,
                UpdateModelInput {
                    expected_revision: another.revision,
                    config: model("陈旧修改", first_connection.id)
                }
            )
            .await
            .is_err()
    );

    client
        .update_provider_connection(
            first,
            UpdateProviderConnection {
                connection_id: first_connection.id,
                scope: ConfigScope::Personal,
                expected_revision: first_connection.revision,
                name: "更新连接".into(),
                base_url: "https://changed.example.test/v1".into(),
                credential: CredentialChange::Replace {
                    api_key: "updated-synthetic-key".into(),
                },
            },
        )
        .await
        .unwrap();
    let effective = client
        .llm_config_for_connectivity_test(first, another.id, ConfigScope::Personal)
        .await
        .unwrap();
    assert_eq!(effective.base_url, "https://changed.example.test/v1");
    assert_eq!(effective.api_key.as_deref(), Some("updated-synthetic-key"));
    assert!(
        client
            .llm_config_for_connectivity_test(second, another.id, ConfigScope::Personal)
            .await
            .is_err()
    );

    assert_template_and_import(
        &db,
        &client,
        admin,
        first,
        second,
        system_connection.id,
        first_connection.id,
        another.id,
    )
    .await;
    assert_video_execution_is_pinned(&client, &db, admin, first, second).await;
    assert_system_backup_remaps_connections_and_excludes_accounts(&client, admin, first).await;

    provider.enabled = false;
    client.update_model_provider(admin, provider).await.unwrap();
    assert!(
        client
            .create_llm(first, model("停用后新模型", first_connection.id))
            .await
            .is_err()
    );
    assert!(
        client
            .llm_config_for_connectivity_test(first, another.id, ConfigScope::Personal)
            .await
            .is_err()
    );
    assert_eq!(
        client
            .list_llm(first, ConfigScope::Personal)
            .await
            .unwrap()
            .iter()
            .filter(|model| model.id > 0)
            .count(),
        4
    );
    server.abort();
}

#[tokio::test]
async fn bootstrap_modalities_share_a_provider_without_colliding_connections() {
    use a4n_api_contract::config::{BootstrapModelInput, ImageConfigInput, ImageSize};
    let db = Arc::new(a4n_migration::test_support::connect_test_database().await);
    let admin = user(&db, "bootstrap-admin", "admin").await;
    let token = uuid::Uuid::new_v4().to_string();
    let worker = ConfigReadWorker::new(a4n_db::DbHandle::new(db), "config-read-worker", &token);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, worker.router()).await.unwrap() });
    let client = ConfigReadWorkerClient::new(format!("http://{address}"), Some(token));
    let binding = ModelConfigBinding {
        provider_id: "custom".into(),
        service_id: "chat".into(),
        connection_id: None,
        scope: ConfigScope::System,
    };
    let mut text = model("bootstrap text", 1);
    text.binding = binding.clone();
    let text = BootstrapModelInput {
        config: text,
        base_url: Some("https://bootstrap.example.test/v1".into()),
        api_key: Some("synthetic-text-key".into()),
    };
    let image = BootstrapModelInput {
        config: ImageConfigInput {
            name: "bootstrap image".into(),
            binding: ModelConfigBinding {
                service_id: "image".into(),
                ..binding
            },
            model: "gpt-image-2.6-sunburst".into(),
            max_concurrent: 1,
            supported_sizes: vec![ImageSize {
                width: 1024,
                height: 1024,
            }],
            pricing: Default::default(),
        },
        base_url: Some("https://bootstrap.example.test/v1".into()),
        api_key: Some("synthetic-image-key".into()),
    };
    assert!(
        client
            .insert_baseline_llm_if_empty(text.clone())
            .await
            .unwrap()
    );
    assert!(
        client
            .insert_baseline_image_if_empty(image.clone())
            .await
            .unwrap()
    );
    assert!(!client.insert_baseline_llm_if_empty(text).await.unwrap());
    assert!(!client.insert_baseline_image_if_empty(image).await.unwrap());
    let connections = client
        .provider_connections(admin, ConfigScope::System)
        .await
        .unwrap();
    assert_eq!(connections.len(), 2);
    assert_ne!(connections[0].name, connections[1].name);
    let llm = client.list_llm(admin, ConfigScope::System).await.unwrap();
    let image = client.list_image(admin, ConfigScope::System).await.unwrap();
    assert_ne!(llm[0].binding.connection_id, image[0].binding.connection_id);
    assert_eq!(llm[0].binding.provider_id, "openai");
    assert_eq!(image[0].binding.provider_id, "openai");
    assert!(llm[0].is_default && image[0].is_default);
    let unbound = client
        .list_image(admin, ConfigScope::Personal)
        .await
        .unwrap()
        .into_iter()
        .find(|model| model.id == -1)
        .unwrap();
    assert!(!unbound.available && !unbound.has_api_key);
    assert!(unbound.base_url.is_empty());
    assert_eq!(unbound.binding.connection_id, None);
    server.abort();
}

async fn assert_template_and_import(
    db: &a4n_db::DatabaseConnection,
    client: &ConfigReadWorkerClient,
    admin: i64,
    first: i64,
    second: i64,
    system_connection: i64,
    personal_connection: i64,
    current_default: i64,
) {
    use a4n_api_contract::config::{
        LegacyModelImportInput, LegacyModelInput, LegacyModelSelection, ModelDiscoveryInput,
    };
    use a4n_api_contract::provider_catalog::{ModelModality, SelectSystemModelInput};
    let mut template = model("系统默认模板", system_connection);
    template.binding.scope = ConfigScope::System;
    let system_model = client.create_llm(admin, template).await.unwrap();
    client
        .set_default_llm(admin, system_model.id, ConfigScope::System)
        .await
        .unwrap();
    let unbound = client
        .list_llm(first, ConfigScope::Personal)
        .await
        .unwrap()
        .into_iter()
        .find(|model| model.id == -1)
        .unwrap();
    assert!(!unbound.has_api_key);
    assert!(unbound.base_url.is_empty());
    let unbound_record = a4n_config_read_core::provider_access::visible_models(
        db,
        first,
        ConfigScope::Personal,
        ModelModality::Llm,
    )
    .await
    .unwrap()
    .into_iter()
    .find(|model| model.record.id() == -1)
    .unwrap();
    assert_eq!(unbound_record.connection_version, None);
    assert!(
        client
            .llm_config_for_connectivity_test(first, -1, ConfigScope::Personal)
            .await
            .is_err()
    );
    assert!(
        client
            .select_system_model(
                second,
                SelectSystemModelInput {
                    modality: ModelModality::Llm,
                    connection_id: personal_connection
                }
            )
            .await
            .is_err()
    );
    client
        .select_system_model(
            first,
            SelectSystemModelInput {
                modality: ModelModality::Llm,
                connection_id: personal_connection,
            },
        )
        .await
        .unwrap();
    let bound = client
        .llm_config_for_connectivity_test(first, -1, ConfigScope::Personal)
        .await
        .unwrap();
    assert_eq!(bound.api_key.as_deref(), Some("updated-synthetic-key"));
    assert_eq!(bound.identity.owner_user_id, Some(first));
    let projected = a4n_config_read_core::provider_access::visible_models(
        db,
        first,
        ConfigScope::Personal,
        ModelModality::Llm,
    )
    .await
    .unwrap()
    .into_iter()
    .find(|model| model.record.id() == -1)
    .unwrap();
    assert_eq!(
        projected.connection_version,
        bound.identity.connection_version
    );
    assert_eq!(
        projected.record.access().connection_id,
        Some(personal_connection)
    );
    client
        .set_default_llm(first, current_default, ConfigScope::Personal)
        .await
        .unwrap();
    client
        .set_default_llm(first, -1, ConfigScope::Personal)
        .await
        .unwrap();
    client
        .set_default_llm(first, current_default, ConfigScope::Personal)
        .await
        .unwrap();
    let discovery = client
        .discovery_connection(
            first,
            ModelDiscoveryInput {
                binding: bound_binding(personal_connection),
            },
        )
        .await
        .unwrap();
    assert_eq!(discovery.api_key.as_deref(), Some("updated-synthetic-key"));
    assert!(
        client
            .discovery_connection(
                second,
                ModelDiscoveryInput {
                    binding: bound_binding(personal_connection)
                }
            )
            .await
            .is_err()
    );

    let legacy = |local_id, name: &str| {
        let mut parameters = serde_json::to_value(model(name, personal_connection)).unwrap();
        parameters.as_object_mut().unwrap().remove("binding");
        LegacyModelInput {
            local_id,
            modality: ModelModality::Llm,
            backend: "openai".into(),
            base_url: Some("https://import.example.test/v1".into()),
            api_key: Some("imported-synthetic-key".into()),
            parameters,
        }
    };
    let input = LegacyModelImportInput {
        source_id: uuid::Uuid::new_v4().to_string(),
        models: vec![legacy(10, "迁移模型一"), legacy(11, "迁移模型二")],
        defaults: vec![LegacyModelSelection {
            modality: ModelModality::Llm,
            local_id: 11,
        }],
        system_keys: Vec::new(),
    };
    let before = client
        .provider_connections(first, ConfigScope::Personal)
        .await
        .unwrap()
        .len();
    let mut invalid = input.clone();
    invalid.defaults[0].local_id = 999;
    assert!(client.import_legacy_models(first, invalid).await.is_err());
    assert_eq!(
        client
            .provider_connections(first, ConfigScope::Personal)
            .await
            .unwrap()
            .len(),
        before
    );
    let receipt = client
        .import_legacy_models(first, input.clone())
        .await
        .unwrap();
    assert_eq!(
        client
            .import_legacy_models(first, input.clone())
            .await
            .unwrap(),
        receipt
    );
    assert_eq!(receipt.models.len(), 2);
    assert_eq!(
        receipt.models[0].connection_id,
        receipt.models[1].connection_id
    );
    assert_eq!(
        client
            .provider_connections(first, ConfigScope::Personal)
            .await
            .unwrap()
            .len(),
        before + 1
    );
    assert!(
        !serde_json::to_string(&receipt)
            .unwrap()
            .contains("imported-synthetic-key")
    );
    let list = client.list_llm(first, ConfigScope::Personal).await.unwrap();
    assert!(
        list.iter()
            .find(|model| model.id == current_default)
            .unwrap()
            .is_default
    );
    assert!(
        client
            .import_legacy_models(second, input.clone())
            .await
            .is_err()
    );
    let mut changed = input;
    changed.models[0].parameters["name"] = serde_json::json!("变更来源内容");
    assert!(client.import_legacy_models(first, changed).await.is_err());
    let imported = client
        .llm_config_for_connectivity_test(first, receipt.models[1].config_id, ConfigScope::Personal)
        .await
        .unwrap();
    assert_eq!(imported.api_key.as_deref(), Some("imported-synthetic-key"));
}

fn bound_binding(connection_id: i64) -> ModelConfigBinding {
    ModelConfigBinding {
        provider_id: "openai".into(),
        service_id: "chat".into(),
        connection_id: Some(connection_id),
        scope: ConfigScope::Personal,
    }
}

async fn assert_video_execution_is_pinned(
    client: &ConfigReadWorkerClient,
    db: &a4n_db::DatabaseConnection,
    admin: i64,
    owner: i64,
    second: i64,
) {
    use a4n_api_contract::config::{VideoConfigInput, VideoDurationMode};
    use a4n_config_read_core::provider_access::{
        ConfigurationCaller, resolve_video_config, restore_video_execution, save_video_execution,
    };
    use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};
    let connection = client
        .create_provider_connection(
            owner,
            CreateProviderConnection {
                provider_id: "grok".into(),
                name: "视频原连接".into(),
                base_url: "https://original-video.example.test/v1".into(),
                api_key: Some("original-video-key".into()),
                scope: ConfigScope::Personal,
            },
        )
        .await
        .unwrap();
    let input = VideoConfigInput {
        name: "固定身份视频模型".into(),
        binding: ModelConfigBinding {
            provider_id: "grok".into(),
            service_id: "video".into(),
            connection_id: Some(connection.id),
            scope: ConfigScope::Personal,
        },
        model: "synthetic-video-model".into(),
        max_concurrent: 1,
        default_width: 1280,
        default_height: 720,
        default_duration_secs: 5,
        min_duration_secs: 1,
        max_duration_secs: 60,
        duration_mode: VideoDurationMode::Range,
        supported_durations_json: None,
        default_fps: 24,
        pricing: Default::default(),
    };
    let model = client.create_video(owner, input.clone()).await.unwrap();
    let error = client
        .delete_provider_connection(
            owner,
            DeleteProviderConnection {
                connection_id: connection.id,
                scope: ConfigScope::Personal,
                expected_revision: connection.revision,
            },
        )
        .await
        .unwrap_err();
    assert!(
        matches!(error, a4n_error::AppError::InvalidArgument(ref message) if message.contains("视频模型") && message.contains("改用其他连接")),
        "{error}"
    );
    assert!(
        client
            .list_video(owner, ConfigScope::Personal)
            .await
            .unwrap()
            .iter()
            .any(|saved| saved.id == model.id)
    );
    let project = a4n_db::project::create_project_record(
        db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: owner,
            title: "视频身份测试".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let video = test_video_record(db, project.id, model.id, &model.model).await;
    let original = resolve_video_config(db, ConfigurationCaller::User(owner), Some(model.id))
        .await
        .unwrap();
    save_video_execution(db, video.id, &original).await.unwrap();
    let saved = a4n_db::config::provider_access::saved_video_execution(db, video.id)
        .await
        .unwrap();
    assert!(!saved.to_string().contains("original-video-key"));
    assert!(saved["api_key"].is_null() && saved["base_url"].is_null());
    a4n_db::video::read_models::mark_generated_video_job_and_prompt_record(
        db,
        video.id,
        "synthetic-original-job",
        None,
        None,
    )
    .await
    .unwrap();
    assert!(
        a4n_db::video::read_models::mark_generated_video_job_and_prompt_record(
            db,
            video.id,
            "conflicting-job",
            None,
            None
        )
        .await
        .is_err()
    );
    assert_eq!(
        a4n_db::video::read_models::generated_video_by_id(db, video.id)
            .await
            .unwrap()
            .unwrap()
            .provider_job_id
            .as_deref(),
        Some("synthetic-original-job")
    );
    client
        .update_provider_connection(
            owner,
            UpdateProviderConnection {
                connection_id: connection.id,
                scope: ConfigScope::Personal,
                expected_revision: connection.revision,
                name: "视频更新连接".into(),
                base_url: "https://replacement-video.example.test/v1".into(),
                credential: CredentialChange::Replace {
                    api_key: "replacement-video-key".into(),
                },
            },
        )
        .await
        .unwrap();
    let changed = resolve_video_config(db, ConfigurationCaller::User(owner), Some(model.id))
        .await
        .unwrap();
    assert_eq!(changed.api_key.as_deref(), Some("replacement-video-key"));
    assert!(save_video_execution(db, video.id, &changed).await.is_err());
    let restored = restore_video_execution(db, video.id).await.unwrap();
    assert_eq!(restored.api_key.as_deref(), Some("original-video-key"));
    assert_eq!(restored.base_url, original.base_url);
    assert_eq!(restored.identity.connection_version, Some(1));
    let previous = a4n_config::provider_credentials::CredentialCipher::from_env().unwrap();
    let replacement = a4n_config::provider_credentials::CredentialCipher::from_base64(
        "c3ludGhldGljLXRlc3Qta2V5LXJvdGF0aW9uLTEyMzQ=",
    )
    .unwrap();
    let transaction = db.begin().await.unwrap();
    assert!(
        a4n_db::config::provider_access::rotate_credential_key(
            &transaction,
            &previous,
            &replacement
        )
        .await
        .unwrap()
            > 1
    );
    transaction.commit().await.unwrap();
    let version = a4n_db::config::provider_access::connection_version(
        db,
        Some(owner),
        connection.id,
        Some(1),
    )
    .await
    .unwrap();
    assert_eq!(
        replacement
            .decrypt(
                Some(owner),
                connection.id,
                1,
                version.credential_ciphertext.as_deref().unwrap()
            )
            .unwrap(),
        "original-video-key"
    );
    assert!(
        previous
            .decrypt(
                Some(owner),
                connection.id,
                1,
                version.credential_ciphertext.as_deref().unwrap()
            )
            .is_err()
    );
    let transaction = db.begin().await.unwrap();
    a4n_db::config::provider_access::rotate_credential_key(&transaction, &replacement, &previous)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    assert_eq!(
        restore_video_execution(db, video.id)
            .await
            .unwrap()
            .api_key
            .as_deref(),
        Some("original-video-key")
    );
    assert!(
        db.execute(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "DELETE FROM provider_connection_version WHERE connection_id = $1 AND version = 1",
            [connection.id.into()]
        ))
        .await
        .is_err()
    );
    db.execute(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "DELETE FROM generated_video WHERE id = $1",
        [video.id.into()],
    ))
    .await
    .unwrap();
    assert_eq!(
        a4n_db::config::provider_access::video_execution_id_for_job(
            db,
            Some(project.id),
            "synthetic-original-job"
        )
        .await
        .unwrap(),
        video.id
    );
    assert_eq!(
        restore_video_execution(db, video.id)
            .await
            .unwrap()
            .api_key
            .as_deref(),
        Some("original-video-key")
    );
    assert_video_admission_is_atomic_and_account_scoped(
        client,
        db,
        admin,
        owner,
        second,
        project.id,
        connection.id,
        input,
    )
    .await;
}

async fn test_video_record(
    db: &a4n_db::DatabaseConnection,
    project_id: i64,
    config_id: i64,
    model: &str,
) -> a4n_domain::media::GeneratedVideoRecord {
    a4n_db::video::read_models::create_generated_video_record(
        db,
        a4n_domain::media::CreateGeneratedVideoRecordDraftInput {
            project_id,
            chapter_id: None,
            video_type: "reference_media_video".into(),
            workflow_mode: Some("reference_media".into()),
            prompt: "synthetic video".into(),
            negative_prompt: None,
            model: model.into(),
            width: 1280,
            height: 720,
            duration_secs: 5.0,
            fps: 24,
            source_video_id: None,
            source_image_id: None,
            provider_job_id: None,
            metadata_json: Some(serde_json::json!({"config_id": config_id})),
        },
    )
    .await
    .unwrap()
}

async fn assert_video_admission_is_atomic_and_account_scoped(
    client: &ConfigReadWorkerClient,
    db: &a4n_db::DatabaseConnection,
    admin: i64,
    first: i64,
    second: i64,
    project_id: i64,
    personal_connection: i64,
    mut template: a4n_api_contract::config::VideoConfigInput,
) {
    use a4n_api_contract::provider_catalog::{ModelModality, SelectSystemModelInput};
    use a4n_config_read_core::provider_access::{
        ConfigurationCaller, admit_video_execution, resolve_video_config,
    };
    let system_connection = client
        .create_provider_connection(
            admin,
            CreateProviderConnection {
                provider_id: "grok".into(),
                name: "系统视频模板连接".into(),
                base_url: "https://system-template.example.test/v1".into(),
                api_key: Some("system-video-template-key".into()),
                scope: ConfigScope::System,
            },
        )
        .await
        .unwrap();
    template.name = "共享参数独立额度".into();
    template.binding.scope = ConfigScope::System;
    template.binding.connection_id = Some(system_connection.id);
    let system_model = client.create_video(admin, template).await.unwrap();
    client
        .set_default_video(admin, system_model.id, ConfigScope::System)
        .await
        .unwrap();
    let unbound = client
        .list_video(second, ConfigScope::Personal)
        .await
        .unwrap()
        .into_iter()
        .find(|model| model.id == -1)
        .unwrap();
    assert!(!unbound.available && !unbound.has_api_key);
    assert!(unbound.base_url.is_empty());
    assert_eq!(unbound.binding.connection_id, None);
    let second_connection = client
        .create_provider_connection(
            second,
            CreateProviderConnection {
                provider_id: "grok".into(),
                name: "第二账号视频连接".into(),
                base_url: "https://second-video.example.test/v1".into(),
                api_key: Some("second-video-key".into()),
                scope: ConfigScope::Personal,
            },
        )
        .await
        .unwrap();
    for (owner, connection_id) in [(first, personal_connection), (second, second_connection.id)] {
        client
            .select_system_model(
                owner,
                SelectSystemModelInput {
                    modality: ModelModality::Video,
                    connection_id,
                },
            )
            .await
            .unwrap();
    }
    let first_config = resolve_video_config(db, ConfigurationCaller::User(first), Some(-1))
        .await
        .unwrap();
    let second_config = resolve_video_config(db, ConfigurationCaller::User(second), Some(-1))
        .await
        .unwrap();
    assert_eq!(first_config.id, second_config.id);
    assert_ne!(
        first_config.identity.connection_id,
        second_config.identity.connection_id
    );
    assert_eq!(second_config.api_key.as_deref(), Some("second-video-key"));
    let first_video = test_video_record(db, project_id, first_config.id, &first_config.model).await;
    let competing_video =
        test_video_record(db, project_id, first_config.id, &first_config.model).await;
    let (one, two) = tokio::join!(
        admit_video_execution(db, first_video.id, &first_config),
        admit_video_execution(db, competing_video.id, &first_config)
    );
    assert_eq!(usize::from(one.is_ok()) + usize::from(two.is_ok()), 1);
    let second_project = a4n_db::project::create_project_record(
        db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: second,
            title: "第二账号独立额度".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let other_video = test_video_record(
        db,
        second_project.id,
        second_config.id,
        &second_config.model,
    )
    .await;
    admit_video_execution(db, other_video.id, &second_config)
        .await
        .unwrap();
    let first_active = a4n_db::config::provider_access::active_video_execution_ids(
        db,
        first_config.id,
        Some(first),
        personal_connection,
    )
    .await
    .unwrap();
    let second_active = a4n_db::config::provider_access::active_video_execution_ids(
        db,
        second_config.id,
        Some(second),
        second_connection.id,
    )
    .await
    .unwrap();
    assert_eq!(first_active.len(), 1);
    assert_eq!(second_active, vec![other_video.id]);
}

struct BackupHost;
#[async_trait::async_trait]
impl a4n_api_contract::config::SettingsAllHostPort for BackupHost {
    async fn modified_prompts(
        &self,
    ) -> Result<Vec<a4n_api_contract::config::PromptRow>, a4n_error::AppError> {
        Ok(vec![])
    }
    async fn prepare_prompt_import(
        &self,
        _: &[a4n_api_contract::config::PromptRow],
    ) -> Result<Vec<(String, String)>, a4n_error::AppError> {
        Ok(vec![])
    }
    async fn import_prompts(
        &self,
        _: Vec<a4n_api_contract::config::PromptRow>,
        _: bool,
    ) -> Result<Vec<String>, a4n_error::AppError> {
        Ok(vec![])
    }
    async fn rollback_prompts(&self, _: Vec<(String, String)>) -> Result<(), a4n_error::AppError> {
        Ok(())
    }
}

async fn assert_system_backup_remaps_connections_and_excludes_accounts(
    client: &ConfigReadWorkerClient,
    admin: i64,
    first: i64,
) {
    use a4n_api_contract::config::{
        ImportAllConfigsInput, SettingsExportApplicationPort, SettingsImportApplicationPort,
    };
    use a4n_config_read_core::settings::{AllConfigsExport, ModelDraft};
    assert!(
        client
            .export_all_configs_to_json(first, &BackupHost)
            .await
            .is_err()
    );
    let raw = client
        .export_all_configs_to_json(admin, &BackupHost)
        .await
        .unwrap();
    assert!(!raw.contains("updated-synthetic-key") && !raw.contains("system-video-template-key"));
    let mut backup: AllConfigsExport = serde_json::from_str(&raw).unwrap();
    assert_eq!(backup.version, "4.0");
    assert!(
        backup
            .models
            .iter()
            .all(|model| model.config.binding().scope == ConfigScope::System)
    );
    assert!(
        backup
            .models
            .iter()
            .all(|model| model.config.name() != "更新模型")
    );
    let source = backup
        .connections
        .iter()
        .find(|connection| connection.provider_id == "openai")
        .unwrap()
        .id;
    backup
        .connections
        .iter_mut()
        .find(|connection| connection.id == source)
        .unwrap()
        .name = "备份恢复的新连接".into();
    let template = backup
        .models
        .iter_mut()
        .find(|model| matches!(&model.config, ModelDraft::Llm(_)))
        .unwrap();
    if let ModelDraft::Llm(input) = &mut template.config {
        input.name = "备份恢复的新模板".into();
    }
    template.is_default = false;
    let restored = serde_json::to_string(&backup).unwrap();
    client
        .import_all_configs(
            admin,
            &BackupHost,
            ImportAllConfigsInput {
                settings_json: restored.clone(),
                overwrite: false,
            },
        )
        .await
        .unwrap();
    let connection = client
        .provider_connections(admin, ConfigScope::System)
        .await
        .unwrap()
        .into_iter()
        .find(|row| row.name == "备份恢复的新连接")
        .unwrap();
    assert_ne!(connection.id, source);
    let model = client
        .list_llm(admin, ConfigScope::System)
        .await
        .unwrap()
        .into_iter()
        .find(|row| row.name == "备份恢复的新模板")
        .unwrap();
    assert_eq!(model.binding.connection_id, Some(connection.id));
    assert_eq!(
        client
            .llm_config_for_connectivity_test(admin, model.id, ConfigScope::System)
            .await
            .unwrap()
            .api_key
            .as_deref(),
        Some("synthetic-worker-key")
    );
    let before = client
        .provider_connections(admin, ConfigScope::System)
        .await
        .unwrap()
        .len();
    let bad = backup
        .connections
        .iter_mut()
        .find(|row| row.id == source)
        .unwrap();
    bad.name = "不应残留的连接".into();
    bad.credential_ciphertext.as_mut().unwrap()[0] ^= 1;
    assert!(
        client
            .import_all_configs(
                admin,
                &BackupHost,
                ImportAllConfigsInput {
                    settings_json: serde_json::to_string(&backup).unwrap(),
                    overwrite: false
                }
            )
            .await
            .is_err()
    );
    assert_eq!(
        client
            .provider_connections(admin, ConfigScope::System)
            .await
            .unwrap()
            .len(),
        before
    );
}
