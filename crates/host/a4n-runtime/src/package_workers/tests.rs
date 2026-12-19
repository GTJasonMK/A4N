use super::*;

#[test]
fn startup_agent_cannot_authenticate_before_contract_validation() {
    let registry = PackageWorkerRegistry::new(
        AppConfig::default(),
        Arc::new(ServiceManager::new(Vec::new()).unwrap()),
    )
    .unwrap();
    registry.clients.write().unwrap().insert(
        "agent-worker".into(),
        RegisteredWorker {
            client: HttpWorkerClient::new("http://127.0.0.1:1", "agent-worker"),
            token: "startup-test-credential".into(),
            state: WorkerRegistrationState::Starting,
            active_calls: Default::default(),
        },
    );
    assert!(registry.client("agent-worker").is_err());
    assert!(registry.agent_result_client().is_err());
    assert!(!registry.is_available("agent-worker"));
    assert!(!registry.agent_token_matches(Some("startup-test-credential")));
    for state in [
        WorkerRegistrationState::Ready,
        WorkerRegistrationState::Stopping,
    ] {
        registry
            .clients
            .write()
            .unwrap()
            .get_mut("agent-worker")
            .unwrap()
            .state = state;
        assert!(registry.agent_token_matches(Some("startup-test-credential")));
        assert_eq!(
            registry.is_available("agent-worker"),
            state == WorkerRegistrationState::Ready
        );
    }
    registry.revoke("agent-worker");
    assert!(!registry.agent_token_matches(Some("startup-test-credential")));
}

#[cfg(unix)]
fn fixture_binary(directory: &std::path::Path, name: &str, version: &str, compatible: bool) {
    use std::os::unix::fs::PermissionsExt;
    let metadata = a4n_process_catalog::stateful_worker_catalog_entry_ref(name).unwrap();
    let executable = std::env::current_exe()
        .unwrap()
        .to_string_lossy()
        .replace('\'', "'\\''");
    let binary = directory.join(&metadata.launcher);
    std::fs::write(&binary, format!(
        "#!/bin/sh\nA4N_PACKAGE_WORKER_FIXTURE_NAME='{name}' A4N_PACKAGE_WORKER_FIXTURE_VERSION='{version}' A4N_PACKAGE_WORKER_FIXTURE_COMPATIBLE='{compatible}' exec '{executable}' --exact package_workers::tests::worker_process_fixture --nocapture\n"
    )).unwrap();
    std::fs::set_permissions(binary, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn installed(data_dir: &std::path::Path, requested: &[String]) {
    use a4n_process_catalog::*;
    let lock = PackageInstallationLock {
        schema_version: PACKAGE_INSTALLATION_LOCK_SCHEMA_VERSION,
        packages: resolve_capability_package_set(requested)
            .unwrap()
            .packages
            .into_iter()
            .map(|id| PackageInstallationEntry {
                id,
                version: "1.0.0".into(),
                root: "builtin".into(),
                manifest_sha256: "a".repeat(64),
            })
            .collect(),
    };
    write_package_installation_lock_atomic(&package_installation_lock_path(data_dir), &lock)
        .unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn optional_worker_lifecycle_uses_one_live_registry() {
    if std::env::var_os("A4N_PACKAGE_WORKER_SCENARIO").is_none() {
        let directory = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("A4N_PACKAGE_WORKER_SCENARIO", directory.path())
            .env("A4N_SIDECAR_BIN_DIR", directory.path())
            .args([
                "--exact",
                "package_workers::tests::optional_worker_lifecycle_uses_one_live_registry",
                "--nocapture",
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("PACKAGE_WORKER_LIFECYCLE_VERIFIED")
        );
        return;
    }
    let root = std::path::PathBuf::from(std::env::var_os("A4N_PACKAGE_WORKER_SCENARIO").unwrap());
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    installed(&data, &[]);
    let registry = Arc::new(
        PackageWorkerRegistry::new(
            AppConfig {
                data_dir: data.clone(),
                database_url: "postgres://fixture:fixture@127.0.0.1:1/unused".into(),
                cache_dir: root.join("cache"),
                temp_dir: root.join("tmp"),
                log_dir: root.join("logs"),
                ..Default::default()
            },
            Arc::new(ServiceManager::new(Vec::new()).unwrap()),
        )
        .unwrap(),
    );
    let names = [
        "agent-worker",
        "canvas-record-worker",
        "manga-record-worker",
        "video-record-worker",
        "source-snapshot-worker",
        "import-review-read-worker",
    ];
    for name in names {
        assert!(registry.client(name).is_err());
    }
    assert!(
        registry
            .start(&["video-record-worker".into()])
            .await
            .unwrap_err()
            .contains("not installed")
    );
    registry
        .stop(&["video-record-worker".into()])
        .await
        .unwrap();
    installed(
        &data,
        &[
            "agent".into(),
            "canvas".into(),
            "manga".into(),
            "video".into(),
            "lineage-view".into(),
            "external-import".into(),
        ],
    );
    fixture_binary(&root, "manga-record-worker", "1.0.0", false);
    assert!(
        registry
            .start(&["manga-record-worker".into()])
            .await
            .unwrap_err()
            .contains("contract mismatch")
    );
    assert!(registry.client("manga-record-worker").is_err());
    fixture_binary(&root, "video-record-worker", "1.0.0", false);
    assert!(
        registry
            .start(&["video-record-worker".into()])
            .await
            .unwrap_err()
            .contains("contract mismatch")
    );
    assert!(registry.client("video-record-worker").is_err());
    assert!(
        registry.processes.lock().await["video-record-worker"]
            .child
            .is_none()
    );
    fixture_binary(&root, "agent-worker", "1.0.0", false);
    assert!(
        registry
            .start(&["agent-worker".into()])
            .await
            .unwrap_err()
            .contains("contract mismatch")
    );
    assert!(registry.client("agent-worker").is_err());
    assert!(
        !registry
            .clients
            .read()
            .unwrap()
            .contains_key("agent-worker")
    );
    for name in names {
        fixture_binary(&root, name, "1.0.0", true);
    }
    let workers = names.map(String::from).to_vec();
    registry.start(&workers).await.unwrap();
    let mut pids = HashMap::new();
    for (name, slot) in registry.processes.lock().await.iter() {
        pids.insert(name.clone(), slot.child.as_ref().unwrap().id().unwrap());
    }
    registry.start(&workers).await.unwrap();
    registry
        .start(&["project-access-worker".into()])
        .await
        .unwrap();
    assert_eq!(registry.processes.lock().await.len(), names.len());
    for name in names {
        assert_eq!(
            registry.processes.lock().await[name]
                .child
                .as_ref()
                .unwrap()
                .id(),
            Some(pids[name])
        );
        assert_eq!(
            registry
                .client(name)
                .unwrap()
                .health()
                .await
                .unwrap()
                .version,
            "1.0.0"
        );
    }
    let agent_token = registry.clients.read().unwrap()["agent-worker"]
        .token
        .clone();
    assert!(!registry.agent_token_matches(None));
    assert!(!registry.agent_token_matches(Some("invalid")));
    assert!(registry.agent_token_matches(Some(&agent_token)));
    let stopping = registry.clone();
    let stop = tokio::spawn(async move { stopping.stop(&["agent-worker".into()]).await });
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while registry.clients.read().unwrap()["agent-worker"].state
            == WorkerRegistrationState::Ready
        {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    assert!(registry.client("agent-worker").is_err());
    assert!(
        registry.agent_token_matches(Some(&agent_token)),
        "graceful shutdown must still authenticate result-saving callbacks"
    );
    assert!(
        registry.agent_result_client().is_ok(),
        "stopping must retain late result transport"
    );
    stop.await.unwrap().unwrap();
    assert!(registry.agent_result_client().is_err());
    assert!(!registry.agent_token_matches(Some(&agent_token)));
    registry.start(&["agent-worker".into()]).await.unwrap();
    let agent_token = registry.clients.read().unwrap()["agent-worker"]
        .token
        .clone();
    let old_video = registry.client("video-record-worker").unwrap();
    registry
        .stop(&["video-record-worker".into()])
        .await
        .unwrap();
    assert!(registry.client("video-record-worker").is_err());
    assert!(old_video.health().await.is_err());
    assert_eq!(
        unsafe { libc::kill(pids["video-record-worker"] as libc::pid_t, 0) },
        -1
    );
    assert!(
        registry
            .client("agent-worker")
            .unwrap()
            .health()
            .await
            .is_ok()
    );
    fixture_binary(&root, "video-record-worker", "2.0.0", true);
    registry
        .start(&["video-record-worker".into()])
        .await
        .unwrap();
    assert_eq!(
        registry
            .client("video-record-worker")
            .unwrap()
            .health()
            .await
            .unwrap()
            .version,
        "2.0.0"
    );
    registry
        .processes
        .lock()
        .await
        .get_mut("agent-worker")
        .unwrap()
        .child
        .as_mut()
        .unwrap()
        .kill()
        .await
        .unwrap();
    registry.supervise();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let token_changed = registry
                .clients
                .read()
                .unwrap()
                .get("agent-worker")
                .is_some_and(|entry| {
                    entry.state == WorkerRegistrationState::Ready && entry.token != agent_token
                });
            if token_changed {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    assert!(!registry.agent_token_matches(Some(&agent_token)));
    assert!(
        registry
            .client("agent-worker")
            .unwrap()
            .health()
            .await
            .is_ok()
    );
    registry.shutdown().await.unwrap();
    assert!(registry.processes.lock().await.is_empty());
    assert!(!registry.agent_token_matches(Some(&agent_token)));
    for name in names {
        assert!(registry.client(name).is_err());
    }
    assert!(registry.start(&workers).await.is_err());
    println!("PACKAGE_WORKER_LIFECYCLE_VERIFIED");
}

#[tokio::test]
async fn worker_process_fixture() {
    use a4n_worker_contract::{
        WORKER_SCHEMA_VERSION, WorkerCapabilities, WorkerCapability, WorkerHealth,
        WorkerHealthStatus,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let Ok(name) = std::env::var("A4N_PACKAGE_WORKER_FIXTURE_NAME") else {
        return;
    };
    let metadata = a4n_process_catalog::stateful_worker_catalog_entry_ref(&name).unwrap();
    let listener = tokio::net::TcpListener::bind(std::env::var(&metadata.addr_env).unwrap())
        .await
        .unwrap();
    let token = std::env::var(format!(
        "A4N_{}_TOKEN",
        name.replace('-', "_").to_ascii_uppercase()
    ))
    .unwrap();
    let worker_id = if name == "agent-worker" {
        std::env::var("A4N_AGENT_WORKER_ID").unwrap()
    } else {
        name.clone()
    };
    let shutdown = a4n_worker_runtime::wait_for_shutdown_signal();
    tokio::pin!(shutdown);
    loop {
        let (mut stream, _) = tokio::select! {
            accepted = listener.accept() => accepted.unwrap(),
            _ = &mut shutdown => {
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                return;
            }
        };
        let mut bytes = Vec::new();
        loop {
            let mut chunk = [0_u8; 4096];
            let read = stream.read(&mut chunk).await.unwrap();
            if read == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..read]);
            if bytes.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }
        let request = String::from_utf8(bytes).unwrap().to_ascii_lowercase();
        let authorized = request.lines().any(|line| {
            line == format!(
                "{}: {token}",
                a4n_worker_contract::worker_auth_header(&name)
            )
        });
        let (status, body) = if !authorized {
            ("401 Unauthorized", "{}".into())
        } else if request.starts_with("get /healthz ") {
            (
                "200 OK",
                serde_json::to_string(&WorkerHealth {
                    schema_version: WORKER_SCHEMA_VERSION,
                    worker_id: worker_id.clone(),
                    status: WorkerHealthStatus::Healthy,
                    version: std::env::var("A4N_PACKAGE_WORKER_FIXTURE_VERSION").unwrap(),
                })
                .unwrap(),
            )
        } else {
            (
                "200 OK",
                serde_json::to_string(&WorkerCapabilities {
                    schema_version: WORKER_SCHEMA_VERSION,
                    worker_id: worker_id.clone(),
                    capabilities: metadata
                        .capabilities
                        .iter()
                        .map(|capability| WorkerCapability {
                            name: capability.clone(),
                            enabled: true,
                            version: if std::env::var("A4N_PACKAGE_WORKER_FIXTURE_COMPATIBLE")
                                .unwrap()
                                == "true"
                            {
                                metadata.capability_version.clone()
                            } else if name == "agent-worker" {
                                "agent-worker-v9".into()
                            } else if name == "manga-record-worker" {
                                "manga-record-v13".into()
                            } else {
                                "incompatible".into()
                            },
                        })
                        .collect(),
                })
                .unwrap(),
            )
        };
        stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
    }
}
