use std::{net::TcpListener, path::PathBuf, process::Stdio, time::Duration};

use a4n_process_catalog::{
    PackageStore, StatefulWorkerCatalogEntry, stateful_worker_catalog_entry_ref,
};
use a4n_worker_client::{WorkerClientConfig, WorkerHealthStatus};
use tokio::process::Command;

use super::*;

impl PackageWorkerRegistry {
    pub(super) async fn ensure_running(
        &self,
        name: &str,
        slot: &mut WorkerSlot,
    ) -> Result<(), String> {
        if let Some(child) = &mut slot.child {
            let exited = child
                .try_wait()
                .map_err(|error| error.to_string())?
                .is_some();
            let ready = self
                .clients
                .read()
                .expect("Worker registry lock poisoned")
                .get(name)
                .is_some_and(|entry| entry.state == WorkerRegistrationState::Ready);
            if !exited && ready {
                return Ok(());
            }
            self.stop_slot(name, slot).await?;
        }
        let selected =
            a4n_process_catalog::selected_worker_names_for_installation(&self.config.data_dir)?;
        if selected
            .as_ref()
            .is_some_and(|selected| !selected.contains(name))
        {
            return Err(format!("Worker {name} capability package is not installed"));
        }
        let metadata = stateful_worker_catalog_entry_ref(name)
            .ok_or_else(|| format!("unknown Worker {name}"))?;
        let binary = self.binary(metadata)?;
        let reservation = TcpListener::bind("127.0.0.1:0").map_err(|error| error.to_string())?;
        let address = reservation
            .local_addr()
            .map_err(|error| error.to_string())?;
        let token = uuid::Uuid::new_v4().to_string();
        let worker_id = if name == "agent-worker" {
            format!("a4n-agent:{}", uuid::Uuid::new_v4())
        } else {
            name.to_string()
        };
        let client = HttpWorkerClient::new(format!("http://{address}"), &worker_id)
            .with_auth_header(a4n_worker_contract::worker_auth_header(name))
            .with_auth_token(&token);
        let health_client = HttpWorkerClient::with_config(
            format!("http://{address}"),
            &worker_id,
            WorkerClientConfig::new(Duration::from_secs(1), Duration::from_secs(1)),
        )
        .with_auth_header(a4n_worker_contract::worker_auth_header(name))
        .with_auth_token(&token);
        let mut command = Command::new(&binary);
        command
            .env(&metadata.addr_env, address.to_string())
            .env(
                format!("A4N_{}_TOKEN", name.replace('-', "_").to_ascii_uppercase()),
                &token,
            )
            .env("A4N_DATABASE_URL", &self.config.database_url)
            .env("A4N_DATA_DIR", &self.config.data_dir)
            .env("A4N_CACHE_DIR", &self.config.cache_dir)
            .env("A4N_TEMP_DIR", &self.config.temp_dir)
            .env("A4N_LOG_DIR", &self.config.log_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .kill_on_drop(true);
        if name == "agent-worker" {
            command.env("A4N_AGENT_WORKER_ID", &worker_id);
        }
        a4n_process_catalog::configure_component_library_path(command.as_std_mut(), &binary)
            .map_err(|error| format!("Worker {name} 共享运行库路径无效: {error}"))?;
        a4n_worker_runtime::configure_parent_death_signal(command.as_std_mut());
        drop(reservation);
        slot.child = Some(
            command
                .spawn()
                .map_err(|error| format!("start Worker {name}: {error}"))?,
        );
        self.clients
            .write()
            .expect("Worker registry lock poisoned")
            .insert(
                name.into(),
                RegisteredWorker {
                    client,
                    token,
                    state: WorkerRegistrationState::Starting,
                    active_calls: Default::default(),
                },
            );
        let result = wait_ready(
            slot.child.as_mut().expect("spawned Worker"),
            &health_client,
            metadata,
        )
        .await;
        if let Err(error) = result {
            return match self.stop_slot(name, slot).await {
                Ok(()) => Err(error),
                Err(cleanup) => Err(format!("{error}; {cleanup}")),
            };
        }
        self.clients
            .write()
            .expect("Worker registry lock poisoned")
            .get_mut(name)
            .expect("registered Worker")
            .state = WorkerRegistrationState::Ready;
        Ok(())
    }

    fn binary(&self, metadata: &StatefulWorkerCatalogEntry) -> Result<PathBuf, String> {
        if let Some(binary) =
            PackageStore::new(&self.config.data_dir).resolve_binary(&metadata.launcher)?
        {
            return Ok(binary);
        }
        let env_name = format!(
            "A4N_{}_BINARY",
            metadata.name.replace('-', "_").to_ascii_uppercase()
        );
        let binary = match a4n_config::optional_non_empty_env_path(&env_name)
            .map_err(|error| error.to_string())?
        {
            Some(binary) => Some(binary),
            None => match a4n_process_catalog::release_manifest_path()? {
                Some(path) => {
                    let manifest = a4n_process_catalog::load_release_manifest(&path)?;
                    let entry = manifest
                        .binaries
                        .iter()
                        .find(|entry| entry.service == metadata.name)
                        .ok_or_else(|| {
                            format!("release manifest has no Worker {}", metadata.name)
                        })?;
                    Some(
                        path.parent()
                            .ok_or("release manifest has no parent")?
                            .join(&entry.path),
                    )
                }
                None => crate::sidecar_clients::bundled_binary_path(&metadata.launcher)?,
            },
        }
        .ok_or_else(|| format!("Worker {} executable is missing", metadata.name))?;
        self.service_manager
            .verify_bundled_binary(&metadata.name, &binary)
            .map_err(|error| error.to_string())?;
        Ok(binary)
    }

    pub(super) async fn stop_slot(&self, name: &str, slot: &mut WorkerSlot) -> Result<(), String> {
        if let Some(entry) = self
            .clients
            .write()
            .expect("Worker registry lock poisoned")
            .get_mut(name)
        {
            if entry.state == WorkerRegistrationState::Ready {
                entry.state = WorkerRegistrationState::Stopping;
            }
        }
        let Some(child) = &mut slot.child else {
            self.revoke(name);
            return Ok(());
        };
        terminate_child(child)
            .await
            .map_err(|error| format!("stop Worker {name}: {error}"))?;
        slot.child = None;
        self.revoke(name);
        Ok(())
    }
}

async fn terminate_child(child: &mut Child) -> std::io::Result<()> {
    if child.try_wait()?.is_some() {
        return Ok(());
    }
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        let result = unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
        if result != 0 && child.try_wait()?.is_none() {
            return Err(std::io::Error::last_os_error());
        }
        if let Ok(status) = tokio::time::timeout(Duration::from_secs(5), child.wait()).await {
            status?;
            return Ok(());
        }
    }
    child.kill().await
}

async fn wait_ready(
    child: &mut Child,
    client: &HttpWorkerClient,
    metadata: &StatefulWorkerCatalogEntry,
) -> Result<(), String> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            return Err(format!(
                "Worker {} exited before readiness: {status}",
                metadata.name
            ));
        }
        let error = match client.health().await {
            Ok(health) if health.status == WorkerHealthStatus::Healthy => {
                let capabilities = client
                    .capabilities()
                    .await
                    .map_err(|error| error.to_string())?;
                if metadata.capabilities.iter().any(|capability| {
                    !capabilities.has_enabled_capability(capability, &metadata.capability_version)
                }) {
                    return Err(format!(
                        "Worker {} capability contract mismatch",
                        metadata.name
                    ));
                }
                return Ok(());
            }
            Ok(_) => "unhealthy".into(),
            Err(error) => error.to_string(),
        };
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "Worker {} readiness timed out: {error}",
                metadata.name
            ));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}
