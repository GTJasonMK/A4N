use super::{ConnectionWrite, records, user};
use a4n_config::provider_credentials::CredentialCipher;
use a4n_domain::provider_access::ModelModality;
use a4n_error::AppError;
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};

async fn model_snapshot(db: &impl ConnectionTrait, table: &str, id: i64) -> serde_json::Value {
    db.query_one(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!("SELECT to_jsonb(m) AS model FROM {table} m WHERE id=$1"),
        [id.into()],
    ))
    .await
    .unwrap()
    .unwrap()
    .try_get("", "model")
    .unwrap()
}

#[tokio::test]
async fn referenced_connections_return_actionable_errors_without_changing_models_or_credentials() {
    let db = a4n_migration::test_support::connect_test_database().await;
    let account = user(&db, "connection-reference-owner").await;
    let cipher = CredentialCipher::from_env().unwrap();
    for owner in [Some(account), None] {
        let transaction = db.begin().await.unwrap();
        let connection = records::allocate_connection_id(&transaction).await.unwrap();
        records::insert_connection(
            &transaction,
            ConnectionWrite {
                id: connection,
                owner_user_id: owner,
                provider_id: "qwen",
                name: "referenced connection",
                base_url: "https://relay.example.test/v1",
                credential_ciphertext: Some(
                    cipher
                        .encrypt(owner, connection, 1, "retained-key")
                        .unwrap(),
                ),
                version: 1,
            },
        )
        .await
        .unwrap();
        transaction.commit().await.unwrap();
        for (index, (kind, label, service, model, fields, values)) in [
            (ModelModality::Video, "视频模型", "video", "wan2.7-t2v",
             "backend,max_concurrent,default_width,default_height,default_duration_secs,min_duration_secs,max_duration_secs,duration_mode,default_fps",
             "'dashscope-video',1,1280,720,5,1,15,'range',24"),
            (ModelModality::Llm, "文本模型", "text", "qwen3.8-plus",
             "provider,base_url,max_concurrent,timeout_secs,max_context_tokens,max_output_tokens,agent_protocol",
             "'qwen','https://relay.example.test/v1',1,30,8192,2048,'native_tool_calling'"),
            (ModelModality::Image, "图片模型", "image", "qwen-image-3.0",
             "backend,max_concurrent,supported_sizes_json",
             "'dashscope-image',1,'[{\"width\":1024,\"height\":1024}]'"),
            (ModelModality::Embedding, "Embedding 模型", "embedding", "text-embedding-v4",
             "backend,dimension,batch_size", "'api',1024,16"),
        ].into_iter().enumerate() {
            let id = 9000 + index as i64;
            let table = records::model_table(kind);
            db.execute(Statement::from_sql_and_values(DbBackend::Postgres, format!(
                "INSERT INTO {table} (id,owner_user_id,provider_id,service_id,connection_id,config_revision,name,model,pricing_json,is_default,created_at,updated_at,{fields})
                 VALUES ($1,$2,'qwen',$3,$4,1,$5,$6,'{{}}',false,now(),now(),{values})"
            ), [id.into(),owner.into(),service.into(),connection.into(),label.into(),model.into()])).await.unwrap();
            let original = model_snapshot(&db, table, id).await;
            let transaction = db.begin().await.unwrap();
            let error = records::delete_connection(&transaction, owner, connection, 1).await.unwrap_err();
            assert!(matches!(error, AppError::InvalidArgument(ref message) if message.contains(label) && message.contains("改用其他连接")), "{error}");
            transaction.commit().await.expect("business rejection must not abort PostgreSQL transactions");
            assert_eq!(model_snapshot(&db, table, id).await, original);
            let credentials = records::connection_version(&db, owner, connection, Some(1)).await.unwrap();
            assert_eq!(credentials.summary.base_url, "https://relay.example.test/v1");
            assert_eq!(cipher.decrypt(owner, connection, 1, credentials.credential_ciphertext.as_deref().unwrap()).unwrap(), "retained-key");
            db.execute(Statement::from_sql_and_values(DbBackend::Postgres,
                format!("DELETE FROM {table} WHERE id=$1"),[id.into()])).await.unwrap();
        }
        let transaction = db.begin().await.unwrap();
        records::delete_connection(&transaction, owner, connection, 1)
            .await
            .unwrap();
        transaction.commit().await.unwrap();
        assert!(
            records::connection_version(&db, owner, connection, None)
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn template_bindings_block_deletion_until_the_connection_is_rebound() {
    let db = a4n_migration::test_support::connect_test_database().await;
    let owner = user(&db, "template-connection-owner").await;
    let transaction = db.begin().await.unwrap();
    let connection = records::allocate_connection_id(&transaction).await.unwrap();
    records::insert_connection(
        &transaction,
        ConnectionWrite {
            id: connection,
            owner_user_id: Some(owner),
            provider_id: "openai",
            name: "template connection",
            base_url: "https://relay.example.test/v1",
            credential_ciphertext: None,
            version: 1,
        },
    )
    .await
    .unwrap();
    records::bind_account_template_connection(&transaction, owner, ModelModality::Llm, connection)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let transaction = db.begin().await.unwrap();
    let error = records::delete_connection(&transaction, Some(owner), connection, 1)
        .await
        .unwrap_err();
    assert!(
        matches!(error, AppError::InvalidArgument(ref message) if message.contains("系统模板") && message.contains("改绑其他连接")),
        "{error}"
    );
    transaction.commit().await.unwrap();
    assert_eq!(
        records::account_template_connection_id(&db, owner, ModelModality::Llm)
            .await
            .unwrap(),
        Some(connection)
    );
    let transaction = db.begin().await.unwrap();
    let replacement = records::allocate_connection_id(&transaction).await.unwrap();
    records::insert_connection(
        &transaction,
        ConnectionWrite {
            id: replacement,
            owner_user_id: Some(owner),
            provider_id: "openai",
            name: "replacement connection",
            base_url: "https://new-relay.example.test/v1",
            credential_ciphertext: None,
            version: 1,
        },
    )
    .await
    .unwrap();
    records::bind_account_template_connection(&transaction, owner, ModelModality::Llm, replacement)
        .await
        .unwrap();
    records::delete_connection(&transaction, Some(owner), connection, 1)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    assert!(
        records::connection_version(&db, Some(owner), connection, None)
            .await
            .is_err()
    );
    assert_eq!(
        records::account_template_connection_id(&db, owner, ModelModality::Llm)
            .await
            .unwrap(),
        Some(replacement)
    );
}
