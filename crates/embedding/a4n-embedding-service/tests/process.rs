use a4n_embedding_contract::EmbedTextsPayload;
use a4n_service_protocol::{BodyLimitKind, EMBEDDING_EMBED_TEXTS_PATH, ServiceErrorCode};
use a4n_test_support::process::{
    EMBEDDING_CAPABILITY_VERSION, EMBEDDING_SERVICE_NAME, EmbeddingClient, HttpEmbeddingClient,
    SIDECAR_PROCESS_TEST_TOKEN, ServiceStatus, SidecarProcessTestDir,
    assert_process_concurrency_saturation, assert_protected_route_rejects_invalid_auth,
    assert_route_rejects_malformed_json, assert_route_rejects_oversized_json,
    assert_route_rejects_unknown_payload_field, assert_route_rejects_version_mismatch,
    assert_sidecar_rejects_non_loopback_without_auth, disconnect_during_request_body,
    finish_sidecar, request_context, sidecar_base_url, sidecar_manager_with_dir, start_sidecar,
    trusted_remote_request_context, unused_local_addr,
};
use a4n_test_support::provider_http::{LocalProvider, ProviderResponse, provider_identity};
use serde_json::json;

fn embedding_payload(dimension: usize, text: &str) -> EmbedTextsPayload {
    EmbedTextsPayload {
        identity: a4n_test_support::provider_http::provider_identity("local_hash", ""),
        base_url: None,
        api_key: None,
        model: "local-sha256-hash".to_string(),
        dimension,
        batch_size: 8,
        texts: vec![text.to_string()],
    }
}

#[tokio::test]
async fn embedding_api_service_preserves_embedding_transport() {
    let addr = unused_local_addr();
    let temp_dir = SidecarProcessTestDir::new("embedding");
    assert_sidecar_rejects_non_loopback_without_auth(
        "embedding-non-loopback",
        env!("CARGO_BIN_EXE_a4n-embedding-service"),
        "A4N_EMBEDDING_SERVICE_ADDR",
        Vec::new(),
    )
    .await;
    let manager = sidecar_manager_with_dir(
        EMBEDDING_SERVICE_NAME,
        env!("CARGO_BIN_EXE_a4n-embedding-service"),
        addr,
        "A4N_EMBEDDING_SERVICE_ADDR",
        &temp_dir,
        Vec::new(),
    );
    let process = start_sidecar(&manager, EMBEDDING_SERVICE_NAME).await;
    assert_process_concurrency_saturation(addr, EMBEDDING_SERVICE_NAME, EMBEDDING_EMBED_TEXTS_PATH)
        .await;
    let base_url = sidecar_base_url(addr);
    assert_protected_route_rejects_invalid_auth(&base_url, EMBEDDING_EMBED_TEXTS_PATH).await;
    assert_route_rejects_malformed_json(&base_url, EMBEDDING_EMBED_TEXTS_PATH).await;
    assert_route_rejects_oversized_json(
        &base_url,
        EMBEDDING_EMBED_TEXTS_PATH,
        EMBEDDING_SERVICE_NAME,
        BodyLimitKind::Json,
    )
    .await;
    let client = HttpEmbeddingClient::new_with_auth_token(base_url, SIDECAR_PROCESS_TEST_TOKEN);
    let request = request_context(
        "embedding-process-embed",
        "embedding-process-trace",
        EMBEDDING_CAPABILITY_VERSION,
        embedding_payload(64, "process test"),
    );
    assert_route_rejects_unknown_payload_field(
        &sidecar_base_url(addr),
        EMBEDDING_EMBED_TEXTS_PATH,
        &request,
    )
    .await;
    assert_route_rejects_version_mismatch(
        &sidecar_base_url(addr),
        EMBEDDING_EMBED_TEXTS_PATH,
        &request,
    )
    .await;
    let response = client
        .embed(request)
        .await
        .expect("local_hash embedding should cross the independent process");
    assert_eq!(response.status, ServiceStatus::Ok);
    assert_eq!(
        response
            .payload
            .expect("embedding payload")
            .embeddings
            .first()
            .map(Vec::len),
        Some(64)
    );

    let remote_response = client
        .embed(trusted_remote_request_context(
            "embedding-process-remote-content",
            "embedding-process-remote-content-trace",
            EMBEDDING_CAPABILITY_VERSION,
            embedding_payload(8, "trusted remote text egress"),
        ))
        .await
        .expect("secret-free remote embedding content should remain available");
    assert_eq!(remote_response.status, ServiceStatus::Ok);
    assert_eq!(
        remote_response
            .payload
            .expect("remote embedding payload")
            .embeddings
            .first()
            .map(Vec::len),
        Some(8)
    );

    disconnect_during_request_body(addr, EMBEDDING_EMBED_TEXTS_PATH).await;
    let mut unsupported = embedding_payload(64, "failure then recovery");
    unsupported.identity = provider_identity("fastembed", "");
    let failed = client
        .embed(request_context(
            "embedding-process-failure",
            "embedding-process-failure-trace",
            EMBEDDING_CAPABILITY_VERSION,
            unsupported,
        ))
        .await
        .expect("embedding provider failure should return a typed response");
    assert_eq!(failed.status, ServiceStatus::Error);
    assert_eq!(
        failed.error.expect("embedding provider error").code,
        ServiceErrorCode::ConfigurationError
    );
    let recovered = client
        .embed(request_context(
            "embedding-process-after-failure",
            "embedding-process-after-failure-trace",
            EMBEDDING_CAPABILITY_VERSION,
            embedding_payload(8, "still responsive"),
        ))
        .await
        .expect("embedding service should recover after a provider failure");
    assert_eq!(recovered.status, ServiceStatus::Ok);
    assert_eq!(
        recovered
            .payload
            .expect("recovered embedding payload")
            .embeddings
            .first()
            .map(Vec::len),
        Some(8)
    );

    let upstream = LocalProvider::start(|request| {
        assert_eq!(request.uri, "/embeddings");
        assert_eq!(request.headers["authorization"], "Bearer mock-key");
        let body: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
        assert_eq!(body["model"], "mock-embedding");
        assert_eq!(body["input"], json!(["request sent once"]));
        ProviderResponse::json(
            200,
            json!({"data": [{"index": 0, "embedding": [0.25, 0.75]}]}),
        )
    })
    .await;
    let api_key = "mock-key".to_string();
    let payload = EmbedTextsPayload {
        identity: provider_identity("api", &upstream.base_url),
        base_url: Some(upstream.base_url.clone()),
        api_key: Some(api_key),
        model: "mock-embedding".to_string(),
        dimension: 2,
        batch_size: 1,
        texts: vec!["request sent once".to_string()],
    };
    let mut request = request_context(
        "embedding-api",
        "embedding-api-trace",
        EMBEDDING_CAPABILITY_VERSION,
        payload,
    );
    let denied = client
        .embed(request.clone())
        .await
        .expect("typed credential rejection");
    assert_eq!(denied.error.unwrap().code, ServiceErrorCode::Unauthorized);
    assert!(upstream.requests().is_empty());
    request.secret_policy = a4n_service_protocol::SecretForwardingPolicy::local_user_secret();
    let output = client.embed(request).await.unwrap().payload.unwrap();
    assert_eq!(output.identity.backend, "Api");
    assert_eq!(output.embeddings, vec![vec![0.25, 0.75]]);
    assert_eq!(upstream.requests().len(), 1);
    assert!(
        client
            .list_models(request_context(
                "model-list",
                "model-list-trace",
                EMBEDDING_CAPABILITY_VERSION,
                ()
            ))
            .await
            .is_err()
    );

    finish_sidecar(process, &manager, EMBEDDING_SERVICE_NAME, addr).await;
}
