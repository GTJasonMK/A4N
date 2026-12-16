use super::*;

#[test]
fn worker_auth_header_keeps_the_agent_protocol_distinct() {
    assert_eq!(worker_auth_header("agent-worker"), AGENT_WORKER_AUTH_HEADER);
    assert_eq!(worker_auth_header("admin-worker"), WORKER_AUTH_HEADER);
    assert_eq!(
        worker_auth_header("artifact-media-worker"),
        WORKER_AUTH_HEADER
    );
}

fn valid_request() -> WorkerEnvelope<serde_json::Value> {
    WorkerEnvelope {
        schema_version: WORKER_SCHEMA_VERSION,
        request_id: "request-1".into(),
        trace_id: "trace-1".into(),
        principal: WorkerPrincipal {
            kind: WorkerPrincipalKind::Service,
            subject: "control".into(),
        },
        operation_id: "project.generate".into(),
        idempotency_key: "idem-1".into(),
        project_id: Some(7),
        root_project_id: Some(7),
        target_revision: Some(3),
        runtime_config_snapshot_ref: Some("snapshot-1".into()),
        lease: WorkerLease {
            worker_id: "worker-1".into(),
            epoch: 2,
            fence_token: "fence-2".into(),
            expires_at: "2030-01-01T00:00:00Z".into(),
        },
        payload: serde_json::json!({"command": "run"}),
    }
}

#[test]
fn valid_request_round_trips_and_validates() {
    let request = valid_request();
    request.validate().expect("fixture must be valid");
    let encoded = serde_json::to_string(&request).expect("request should serialize");
    let decoded: WorkerEnvelope<serde_json::Value> =
        serde_json::from_str(&encoded).expect("request should deserialize");
    assert_eq!(decoded, request);
}

#[test]
fn stale_schema_is_rejected_without_echoing_payload() {
    let mut request = valid_request();
    request.schema_version += 1;
    let error = request.validate().expect_err("schema drift must fail");
    assert_eq!(
        error,
        WorkerContractError::SchemaVersion {
            expected: WORKER_SCHEMA_VERSION,
            actual: WORKER_SCHEMA_VERSION + 1,
        }
    );
    assert!(!error.to_string().contains("command"));
}

#[test]
fn lease_and_project_relations_are_checked_at_the_boundary() {
    let mut request = valid_request();
    request.lease.epoch = 0;
    assert!(matches!(
        request.validate(),
        Err(WorkerContractError::InvalidValue {
            field: "lease.epoch",
            ..
        })
    ));

    let mut request = valid_request();
    request.project_id = None;
    assert_eq!(
        request.validate().expect_err("root project needs project"),
        WorkerContractError::InvalidRelation("root_project_id requires project_id")
    );
}

#[test]
fn unknown_fields_are_rejected() {
    let mut value = serde_json::to_value(valid_request()).expect("request should serialize");
    value["unexpected"] = true.into();
    let error = serde_json::from_value::<WorkerEnvelope<serde_json::Value>>(value)
        .expect_err("unknown fields must fail");
    assert!(error.to_string().contains("unknown field"));
}
