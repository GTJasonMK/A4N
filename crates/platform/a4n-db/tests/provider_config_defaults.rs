use a4n_db::config::provider_access::{model_records, set_system_default};
use a4n_db::config::{LlmConfigRecordInput, create_llm_config_record, delete_llm_config_record};
use a4n_domain::provider_access::ModelModality;
use uuid::Uuid;

fn llm_input(name: String, connection_id: i64) -> LlmConfigRecordInput {
    LlmConfigRecordInput {
        access: a4n_domain::provider_access::ModelRecordAccess {
            owner_user_id: None,
            provider_id: "openai".into(),
            service_id: "chat".into(),
            connection_id: Some(connection_id),
            revision: 1,
        },
        name,
        provider: "openai".to_string(),
        base_url: "https://llm.example.test/v1".to_string(),
        api_key_encrypted: None,
        model: "test-model".to_string(),
        max_concurrent: 1,
        timeout_secs: 30,
        max_context_tokens: 8192,
        max_output_tokens: 2048,
        agent_protocol: "native_tool_calling".to_string(),
        extra_body_json: None,
        pricing_json: serde_json::json!({}),
    }
}

#[tokio::test]
async fn default_switch_is_atomic_and_keeps_one_default() {
    let db = a4n_migration::test_support::connect_test_database().await;
    let suffix = Uuid::new_v4();
    use a4n_db::config::provider_access::{
        ConnectionWrite, allocate_connection_id, insert_connection,
    };
    use sea_orm::TransactionTrait;
    let transaction = db.begin().await.unwrap();
    let connection_id = allocate_connection_id(&transaction).await.unwrap();
    insert_connection(
        &transaction,
        ConnectionWrite {
            id: connection_id,
            owner_user_id: None,
            provider_id: "openai",
            name: "default test",
            base_url: "https://llm.example.test/v1",
            credential_ciphertext: None,
            version: 1,
        },
    )
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    let first =
        create_llm_config_record(&db, llm_input(format!("default-a-{suffix}"), connection_id))
            .await
            .unwrap();
    let second =
        create_llm_config_record(&db, llm_input(format!("default-b-{suffix}"), connection_id))
            .await
            .unwrap();

    let transaction = db.begin().await.unwrap();
    set_system_default(&transaction, ModelModality::Llm, first.id)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let transaction = db.begin().await.unwrap();
    assert!(
        set_system_default(&transaction, ModelModality::Llm, i64::MAX)
            .await
            .is_err()
    );
    transaction.rollback().await.unwrap();
    let rows = model_records(&db, None, ModelModality::Llm, None)
        .await
        .unwrap();
    assert_eq!(
        rows.iter()
            .filter(|row| row.record.is_default())
            .map(|row| row.record.id())
            .collect::<Vec<_>>(),
        [first.id]
    );

    let transaction = db.begin().await.unwrap();
    set_system_default(&transaction, ModelModality::Llm, second.id)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let rows = model_records(&db, None, ModelModality::Llm, None)
        .await
        .unwrap();
    assert_eq!(
        rows.iter()
            .filter(|row| row.record.is_default())
            .map(|row| row.record.id())
            .collect::<Vec<_>>(),
        [second.id]
    );

    delete_llm_config_record(&db, first.id).await.unwrap();
    delete_llm_config_record(&db, second.id).await.unwrap();
}
