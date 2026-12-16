use a4n_embedding_contract::{EmbeddingModelPayload, LocalEmbeddingModelSummary};
use a4n_service_protocol::{
    CapabilityTaskEventKind, EMBEDDING_CACHE_DIR_ENV, EMBEDDING_LOCAL_CAPABILITY_VERSION,
    EMBEDDING_LOCAL_SERVICE_NAME, ServiceErrorCode,
};
use a4n_test_support::process::{
    EmbeddingClient, HttpEmbeddingClient, SIDECAR_PROCESS_TEST_TOKEN, ServiceStatus,
    SidecarProcessTestDir, finish_sidecar, force_finish_sidecar, request_context, sidecar_base_url,
    sidecar_manager_with_dir, start_sidecar, unused_local_addr,
};
use tokio::{io::AsyncReadExt, sync::oneshot, task::JoinHandle};

fn local_client(addr: std::net::SocketAddr) -> HttpEmbeddingClient {
    HttpEmbeddingClient::local(sidecar_base_url(addr)).with_auth_token(SIDECAR_PROCESS_TEST_TOKEN)
}

async fn assert_model_catalog(client: &HttpEmbeddingClient) -> LocalEmbeddingModelSummary {
    let response = client
        .list_models(request_context(
            "embedding-process-model-list",
            "embedding-process-model-list-trace",
            EMBEDDING_LOCAL_CAPABILITY_VERSION,
            (),
        ))
        .await
        .expect("FastEmbed model list should cross the independent process");
    assert_eq!(response.status, ServiceStatus::Ok, "{:?}", response.error);
    response
        .payload
        .expect("FastEmbed model list payload")
        .into_iter()
        .find(|model| model.name == "BGESmallZHV15")
        .expect("default FastEmbed model should be listed")
}

fn embedding_process_env(cache_dir: &std::path::Path) -> Vec<(String, String)> {
    let mut env = Vec::new();
    env.push((
        EMBEDDING_CACHE_DIR_ENV.to_string(),
        cache_dir.to_string_lossy().into_owned(),
    ));
    for key in [
        "A4N_ONNXRUNTIME_ROOT",
        "ORT_LIB_PATH",
        "ORT_PREFER_DYNAMIC_LINK",
        "LD_LIBRARY_PATH",
    ] {
        env.push((
            key.to_string(),
            std::env::var(key).unwrap_or_else(|_| {
                panic!("{key} must be configured before the FastEmbed process test")
            }),
        ));
    }
    env
}

fn embedding_model_payload(model: &str) -> EmbeddingModelPayload {
    EmbeddingModelPayload {
        model: model.to_string(),
    }
}

struct HangingHttpEndpoint {
    addr: std::net::SocketAddr,
    task: JoinHandle<()>,
}

impl HangingHttpEndpoint {
    async fn start() -> (Self, oneshot::Receiver<()>, oneshot::Receiver<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("hanging HuggingFace endpoint should bind a loopback port");
        let addr = listener
            .local_addr()
            .expect("hanging HuggingFace endpoint should expose its address");
        let (request_started_tx, request_started_rx) = oneshot::channel();
        let (connection_closed_tx, connection_closed_rx) = oneshot::channel();
        let task = tokio::spawn(async move {
            let (mut stream, _) = listener
                .accept()
                .await
                .expect("hanging HuggingFace endpoint should accept metadata request");
            let mut buffer = [0_u8; 4096];
            let first = stream
                .read(&mut buffer)
                .await
                .expect("HuggingFace metadata request should be readable");
            assert!(
                first > 0,
                "HuggingFace metadata request should not be empty"
            );
            let _ = request_started_tx.send(());
            loop {
                match stream.read(&mut buffer).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            let _ = connection_closed_tx.send(());
        });
        (
            Self { addr, task },
            request_started_rx,
            connection_closed_rx,
        )
    }

    fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    async fn stop(self) {
        tokio::time::timeout(std::time::Duration::from_secs(5), self.task)
            .await
            .expect("hanging HuggingFace endpoint should stop before timeout")
            .expect("hanging HuggingFace endpoint task should join");
    }
}

fn model_cache_path(cache_dir: &std::path::Path, model_code: &str) -> std::path::PathBuf {
    cache_dir.join(format!("models--{model_code}").replace('/', "--"))
}

fn create_incomplete_cache(cache_path: &std::path::Path, cache_dir: &std::path::Path) {
    std::fs::create_dir_all(cache_path.join("snapshots/incomplete")).unwrap();
    let repo_name = cache_path.file_name().expect("model cache repo name");
    std::fs::create_dir_all(cache_dir.join(".locks").join(repo_name)).unwrap();
}

fn create_complete_cache(cache_path: &std::path::Path) {
    let snapshot = cache_path.join("snapshots/complete");
    std::fs::create_dir_all(cache_path.join("refs")).unwrap();
    std::fs::write(cache_path.join("refs/main"), "complete").unwrap();
    for file in [
        "onnx/model.onnx",
        "tokenizer.json",
        "config.json",
        "special_tokens_map.json",
        "tokenizer_config.json",
    ] {
        let path = snapshot.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x").unwrap();
    }
}

#[tokio::test]
async fn embedding_download_stream_idle_releases_huggingface_request() {
    let (endpoint, request_started, connection_closed) = HangingHttpEndpoint::start().await;
    let addr = unused_local_addr();
    let temp_dir = SidecarProcessTestDir::new("embedding-stream-idle");
    let mut embedding_env = embedding_process_env(temp_dir.path());
    embedding_env.push(("HF_ENDPOINT".to_string(), endpoint.base_url()));
    let manager = sidecar_manager_with_dir(
        EMBEDDING_LOCAL_SERVICE_NAME,
        env!("CARGO_BIN_EXE_a4n-embedding-local-service"),
        addr,
        "A4N_EMBEDDING_LOCAL_SERVICE_ADDR",
        &temp_dir,
        embedding_env,
    );
    let process = start_sidecar(&manager, EMBEDDING_LOCAL_SERVICE_NAME).await;
    let idle_client = local_client(addr).with_test_timeouts(
        std::time::Duration::from_secs(1),
        std::time::Duration::from_secs(2),
        std::time::Duration::from_secs(1),
        std::time::Duration::from_secs(1),
    );
    let (event_tx, mut event_rx) = tokio::sync::mpsc::channel(2);
    let idle_task = tokio::spawn(async move {
        idle_client
            .download_model_events(
                request_context(
                    "embedding-process-stream-idle",
                    "embedding-process-stream-idle-trace",
                    EMBEDDING_LOCAL_CAPABILITY_VERSION,
                    embedding_model_payload("BGESmallZHV15"),
                ),
                event_tx,
            )
            .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), request_started)
        .await
        .expect("HuggingFace metadata request should start before timeout")
        .expect("HuggingFace request start signal should be delivered");
    let progress = tokio::time::timeout(std::time::Duration::from_secs(5), event_rx.recv())
        .await
        .expect("embedding sidecar should emit progress before becoming idle")
        .expect("embedding progress event should be delivered");
    assert_eq!(progress.event_kind, CapabilityTaskEventKind::Progress);
    let idle_error = tokio::time::timeout(std::time::Duration::from_secs(5), idle_task)
        .await
        .expect("embedding stream idle timeout should be observed promptly")
        .expect("embedding event client task should join")
        .expect_err("a stalled HuggingFace metadata request must hit the stream idle deadline");
    assert_eq!(idle_error.code, ServiceErrorCode::ServiceUnavailable);
    assert!(idle_error.message.contains("event stream idle timeout"));
    assert!(!idle_error.message.contains(SIDECAR_PROCESS_TEST_TOKEN));
    assert!(!idle_error.message.contains(&endpoint.base_url()));
    tokio::time::timeout(std::time::Duration::from_secs(5), connection_closed)
        .await
        .expect("stream idle cancellation should release the HuggingFace request")
        .expect("HuggingFace connection close signal should be delivered");

    assert_model_catalog(&local_client(addr)).await;
    finish_sidecar(process, &manager, EMBEDDING_LOCAL_SERVICE_NAME, addr).await;
    endpoint.stop().await;
}

#[tokio::test]
async fn local_model_backpressure_and_cache_recovery() {
    let (endpoint, request_started, connection_closed) = HangingHttpEndpoint::start().await;
    let addr = unused_local_addr();
    let temp_dir = SidecarProcessTestDir::new("embedding-local-cache");
    let mut env = embedding_process_env(temp_dir.path());
    env.push(("HF_ENDPOINT".to_string(), endpoint.base_url()));
    let manager = sidecar_manager_with_dir(
        EMBEDDING_LOCAL_SERVICE_NAME,
        env!("CARGO_BIN_EXE_a4n-embedding-local-service"),
        addr,
        "A4N_EMBEDDING_LOCAL_SERVICE_ADDR",
        &temp_dir,
        env,
    );
    let process = start_sidecar(&manager, EMBEDDING_LOCAL_SERVICE_NAME).await;
    let client = local_client(addr);
    let model = assert_model_catalog(&client).await;
    let cache_path = model_cache_path(temp_dir.path(), &model.model_code);

    let event_client = local_client(addr);
    let (event_tx, event_rx) = tokio::sync::mpsc::channel(1);
    let event_task = tokio::spawn(async move {
        event_client
            .download_model_events(
                request_context(
                    "embedding-process-download-backpressure",
                    "embedding-process-download-backpressure-trace",
                    EMBEDDING_LOCAL_CAPABILITY_VERSION,
                    embedding_model_payload("BGESmallZHV15"),
                ),
                event_tx,
            )
            .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), request_started)
        .await
        .expect("HuggingFace metadata request should start before timeout")
        .expect("request start signal should be delivered");
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while event_rx.is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("FastEmbed download should fill the bounded event queue");
    assert!(
        !event_task.is_finished(),
        "a full FastEmbed event queue must apply backpressure"
    );
    drop(event_rx);
    let cancelled = tokio::time::timeout(std::time::Duration::from_secs(5), event_task)
        .await
        .expect("FastEmbed event client should observe cancellation before timeout")
        .expect("FastEmbed event client task should join")
        .expect_err("closed receiver should cancel FastEmbed download");
    assert_eq!(cancelled.code, ServiceErrorCode::Cancelled);

    tokio::time::timeout(std::time::Duration::from_secs(5), connection_closed)
        .await
        .expect("dropping the receiver should close the upstream connection")
        .expect("connection-close signal should be delivered");
    assert_model_catalog(&client).await;
    finish_sidecar(process, &manager, EMBEDDING_LOCAL_SERVICE_NAME, addr).await;
    endpoint.stop().await;

    let unknown_cache = temp_dir.path().join("models--unknown--preserve-me");
    std::fs::create_dir_all(&unknown_cache).unwrap();
    std::fs::write(unknown_cache.join("sentinel"), "keep").unwrap();
    create_incomplete_cache(&cache_path, temp_dir.path());
    let lock_path = temp_dir
        .path()
        .join(".locks")
        .join(cache_path.file_name().unwrap());

    let cleaned = start_sidecar(&manager, EMBEDDING_LOCAL_SERVICE_NAME).await;
    assert!(!cache_path.exists());
    assert!(!lock_path.exists());
    assert!(unknown_cache.join("sentinel").is_file());
    finish_sidecar(cleaned, &manager, EMBEDDING_LOCAL_SERVICE_NAME, addr).await;

    create_complete_cache(&cache_path);
    let complete = start_sidecar(&manager, EMBEDDING_LOCAL_SERVICE_NAME).await;
    assert!(cache_path.exists());
    let response = client
        .list_models(request_context(
            "embedding-process-complete-model-list",
            "embedding-process-complete-model-list-trace",
            EMBEDDING_LOCAL_CAPABILITY_VERSION,
            (),
        ))
        .await
        .expect("complete FastEmbed cache should remain readable");
    assert_eq!(response.status, ServiceStatus::Ok);
    assert!(
        response
            .payload
            .expect("complete model list payload")
            .iter()
            .any(|model| model.name == "BGESmallZHV15" && model.downloaded)
    );
    let deleted = client
        .delete_model(request_context(
            "embedding-process-model-delete",
            "embedding-process-model-delete-trace",
            EMBEDDING_LOCAL_CAPABILITY_VERSION,
            embedding_model_payload("BGESmallZHV15"),
        ))
        .await
        .expect("FastEmbed model delete should cross the independent process");
    assert_eq!(deleted.status, ServiceStatus::Ok);
    assert_eq!(deleted.payload, Some(()));
    assert!(!cache_path.exists());
    force_finish_sidecar(complete, &manager, EMBEDDING_LOCAL_SERVICE_NAME, addr).await;

    create_incomplete_cache(&cache_path, temp_dir.path());
    let recovered = start_sidecar(&manager, EMBEDDING_LOCAL_SERVICE_NAME).await;
    assert!(!cache_path.exists());
    assert!(!lock_path.exists());
    assert!(unknown_cache.join("sentinel").is_file());
    finish_sidecar(recovered, &manager, EMBEDDING_LOCAL_SERVICE_NAME, addr).await;

    let manifest_path = temp_dir.path().join(".a4n-embedding-model-cache-data.json");
    let manifest = std::fs::read(&manifest_path).expect("embedding cache manifest should exist");
    let mut incompatible: serde_json::Value =
        serde_json::from_slice(&manifest).expect("embedding cache manifest should be valid JSON");
    incompatible["format_version"] = serde_json::json!(0);
    std::fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&incompatible).unwrap(),
    )
    .unwrap();
    assert!(
        manager
            .start_sidecar(EMBEDDING_LOCAL_SERVICE_NAME)
            .await
            .is_err()
    );
    std::fs::write(&manifest_path, b"{").unwrap();
    assert!(
        manager
            .start_sidecar(EMBEDDING_LOCAL_SERVICE_NAME)
            .await
            .is_err()
    );
    std::fs::write(&manifest_path, manifest).unwrap();
    let final_process = start_sidecar(&manager, EMBEDDING_LOCAL_SERVICE_NAME).await;
    finish_sidecar(final_process, &manager, EMBEDDING_LOCAL_SERVICE_NAME, addr).await;
}
