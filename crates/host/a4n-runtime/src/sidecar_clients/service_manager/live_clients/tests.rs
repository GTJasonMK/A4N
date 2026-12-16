use super::*;
use a4n_service_manager::{ManagedServiceConfig, ServiceMode};
use a4n_service_protocol::PROMPT_RENDER_CAPABILITY_VERSION;

fn remote_config(service: &str) -> ManagedServiceConfig {
    let mut config = ManagedServiceConfig::remote(service, "https://example.invalid");
    config.remote_security.auth_token_env = Some("A4N_TEST_REMOTE_TOKEN".into());
    config.env.insert(
        "A4N_TEST_REMOTE_TOKEN".into(),
        "remote-test-credential".into(),
    );
    config
}

#[tokio::test]
async fn endpoint_changes_cannot_forward_requests_authorized_only_for_local_sidecars() {
    use a4n_service_protocol::{SecretForwardingPolicy, ServiceRequestContext, TraceContext};
    let manager = Arc::new(
        ServiceManager::new(vec![ManagedServiceConfig::sidecar(
            "prompt",
            "unused-test-binary",
            "http://127.0.0.1:1",
        )])
        .unwrap(),
    );
    let client = prompt(manager.clone());
    manager.configure(remote_config("prompt")).await.unwrap();
    for policy in [
        SecretForwardingPolicy::deny_all(),
        SecretForwardingPolicy::local_user_secret(),
        SecretForwardingPolicy {
            allow_user_secret: true,
            ..SecretForwardingPolicy::trusted_remote_no_secrets()
        },
    ] {
        let request = ServiceRequestContext::new(
            "egress-test",
            TraceContext {
                trace_id: "egress-test".into(),
                parent_span_id: None,
            },
            policy,
        )
        .with_payload(PROMPT_RENDER_CAPABILITY_VERSION, PromptEmptyPayload {})
        .unwrap();
        let error = client.list(request).await.unwrap_err();
        assert_eq!(error.code, ServiceErrorCode::Unauthorized);
    }
}

#[test]
fn actual_remote_endpoint_requires_the_registered_service_egress_policy() {
    use a4n_service_protocol::{SecretForwardingPolicy, ServiceRequestContext, TraceContext};
    let request = ServiceRequestContext::new(
        "remote-test",
        TraceContext {
            trace_id: "remote-test".into(),
            parent_span_id: None,
        },
        SecretForwardingPolicy::trusted_remote_no_secrets(),
    )
    .with_payload("test", ())
    .unwrap();
    for (service, allowed) in [("prompt", true), ("media", false)] {
        let capability = LiveCapability::<dyn a4n_prompt_client::PromptClient> {
            manager: Arc::new(
                ServiceManager::new(vec![ManagedServiceConfig::sidecar(
                    service,
                    "unused-test-binary",
                    "https://example.invalid",
                )])
                .unwrap(),
            ),
            service,
            build: |connection| Arc::new(a4n_prompt_client::HttpPromptClient::new(connection.url)),
        };
        match capability.resolve_for_request(&request) {
            Ok(_) => assert!(allowed),
            Err(error) => {
                assert!(!allowed);
                assert_eq!(error.code, ServiceErrorCode::Unauthorized);
            }
        }
    }
}

async fn health_server(
    service: &'static str,
    token: &'static str,
    version: &'static str,
) -> (String, tokio::task::JoinHandle<()>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut bytes = [0; 4096];
            let read = stream.read(&mut bytes).await.unwrap();
            let request = String::from_utf8_lossy(&bytes[..read]).to_lowercase();
            assert!(request.starts_with("get /healthz "));
            assert!(request.contains(&format!(
                "{}: {token}",
                a4n_service_protocol::SIDECAR_AUTH_HEADER
            )));
            let body = serde_json::json!({"service": service, "status": "healthy", "version": {
            "service_version": version, "protocol_version": a4n_service_protocol::PROTOCOL_VERSION,
            "capability_version": a4n_process_catalog::service_catalog_entry_ref(service).unwrap().capability_version,
        }})
        .to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        }
    });
    (format!("http://{address}"), handle)
}

#[tokio::test]
async fn unavailable_capability_can_be_enabled_and_disabled_without_replacing_the_adapter() {
    let manager =
        Arc::new(ServiceManager::new(vec![ManagedServiceConfig::disabled("media")]).unwrap());
    let client = media(manager.clone());
    assert_eq!(
        client.health().await.unwrap_err().code,
        ServiceErrorCode::CapabilityDisabled
    );
    assert_eq!(manager.config("media").unwrap().mode, ServiceMode::Disabled);
    for (token, version) in [("first-token", "1.0.0"), ("second-token", "2.0.0")] {
        let (url, server) = health_server("media", token, version).await;
        let mut config = ManagedServiceConfig::sidecar("media", "unused-test-binary", url);
        config.env.insert(
            a4n_service_protocol::SIDECAR_AUTH_TOKEN_ENV.into(),
            token.into(),
        );
        manager.configure(config).await.unwrap();
        let health = client.health().await.unwrap();
        assert_eq!(health.version.service_version, version);
        assert_eq!(
            manager
                .health("media")
                .await
                .unwrap()
                .version
                .service_version,
            version
        );
        server.await.unwrap();
    }
    manager
        .configure(ManagedServiceConfig::disabled("media"))
        .await
        .unwrap();
    assert_eq!(
        client.health().await.unwrap_err().code,
        ServiceErrorCode::CapabilityDisabled
    );
}

#[tokio::test]
async fn every_sidecar_port_resolves_services_installed_after_its_creation() {
    let names = [
        "prompt",
        "llm",
        "embedding",
        "rag",
        "image",
        "video",
        "import",
        "export",
        "media",
    ];
    let manager = Arc::new(
        ServiceManager::new(
            names
                .iter()
                .map(|name| ManagedServiceConfig::disabled(*name))
                .collect(),
        )
        .unwrap(),
    );
    let ports = super::super::capabilities::runtime_capabilities(
        crate::RuntimeProfile::Sidecar,
        manager.clone(),
    );
    let clients: Vec<(&'static str, Arc<dyn ServiceClient>)> = vec![
        ("prompt", ports.prompt.unwrap()),
        ("llm", ports.llm.unwrap()),
        ("embedding", ports.embedding.unwrap()),
        ("rag", ports.rag.unwrap()),
        ("image", ports.image.unwrap()),
        ("video", ports.video.unwrap()),
        ("import", ports.import.unwrap()),
        ("export", ports.export.unwrap()),
        ("media", ports.media.unwrap()),
    ];
    for (name, client) in clients {
        assert_eq!(
            client.health().await.unwrap_err().code,
            ServiceErrorCode::CapabilityDisabled
        );
        let (url, server) = health_server(name, "port-test-token", "1.0.0").await;
        let mut config = ManagedServiceConfig::sidecar(name, "unused-test-binary", url);
        config.env.insert(
            a4n_service_protocol::SIDECAR_AUTH_TOKEN_ENV.into(),
            "port-test-token".into(),
        );
        manager.configure(config).await.unwrap();
        assert_eq!(client.health().await.unwrap().service, name);
        assert_eq!(manager.health(name).await.unwrap().service, name);
        server.await.unwrap();
    }
}
