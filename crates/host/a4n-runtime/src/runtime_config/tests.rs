use super::redaction::redacted_snapshot_value;
use super::*;
use serde_json::json;

#[test]
fn runtime_boundary_rejects_model_snapshots_and_unsupported_versions() {
    for field in [
        "llm",
        "image",
        "video",
        "embedding",
        "system_llm_api_key_encrypted",
    ] {
        let mut value = json!({"schema_version": 3});
        value[field] = json!({"api_key_encrypted": "synthetic-secret"});
        assert!(snapshot_from_args(&json!({"runtime_config_snapshot": value})).is_err());
    }
    for version in [1, 2, 4] {
        assert!(
            snapshot_from_args(&json!({"runtime_config_snapshot": {"schema_version": version}}))
                .is_err()
        );
    }
    assert!(snapshot_from_args(&json!({})).unwrap().is_none());
}

#[tokio::test]
async fn detached_context_keeps_account_and_device_routing_and_redacts_secrets() {
    let snapshot = snapshot_from_args(&json!({"runtime_config_snapshot": {
        "schema_version": 3, "client_context": {"frontend_kind": "tauri", "backend_kind": "remote_http", "access_token": "synthetic-token"}
    }})).unwrap().unwrap();
    let redacted = redacted_snapshot_value(&snapshot);
    assert_eq!(redacted["client_context"]["access_token"], "[REDACTED]");
    request_scope(7, Some(snapshot), async {
        let state = tokio::spawn(inherit_runtime_context(async {
            (current_user_id(), uses_client_desktop_embedding())
        }))
        .await
        .unwrap();
        assert_eq!(state, (Some(7), true));
        assert_eq!(
            tokio::spawn(async { current_user_id() }).await.unwrap(),
            None
        );
    })
    .await;
    assert!(current_user_id().is_none());
    assert!(current_snapshot().is_none());
}
