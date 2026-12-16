use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use a4n_config::app_config::AppConfig;
use a4n_error::AppError;
use a4n_service_manager::ServiceManager;
use a4n_worker_client::HttpWorkerClient;
use tokio::{process::Child, sync::Mutex};

mod process;

struct RegisteredWorker {
    client: HttpWorkerClient,
    token: String,
    state: WorkerRegistrationState,
    active_calls: Arc<AtomicUsize>,
}

pub(crate) struct ActiveWorkerCall(Arc<AtomicUsize>);

impl Drop for ActiveWorkerCall {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WorkerRegistrationState {
    Starting,
    Ready,
    Stopping,
}

#[derive(Default)]
struct WorkerSlot {
    desired: bool,
    child: Option<Child>,
}

/// Live access to optional Worker processes. Core startup Workers keep their bootstrap owner.
pub struct PackageWorkerRegistry {
    config: AppConfig,
    service_manager: Arc<ServiceManager>,
    core_workers: HashSet<String>,
    clients: RwLock<HashMap<String, RegisteredWorker>>,
    processes: Mutex<HashMap<String, WorkerSlot>>,
    shutting_down: AtomicBool,
}

impl std::fmt::Debug for PackageWorkerRegistry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PackageWorkerRegistry")
            .finish_non_exhaustive()
    }
}

impl PackageWorkerRegistry {
    pub(crate) fn new(
        config: AppConfig,
        service_manager: Arc<ServiceManager>,
    ) -> Result<Self, AppError> {
        let core_workers = a4n_process_catalog::resolve_capability_package_set(&[])
            .map_err(AppError::ConfigError)?
            .workers
            .into_iter()
            .collect();
        Ok(Self {
            config,
            service_manager,
            core_workers,
            clients: RwLock::new(HashMap::new()),
            processes: Mutex::new(HashMap::new()),
            shutting_down: AtomicBool::new(false),
        })
    }

    pub fn client(&self, worker: &str) -> Result<HttpWorkerClient, AppError> {
        self.registered_client(worker, false)
    }

    pub(crate) fn retain_call(&self, worker: &str) -> Result<ActiveWorkerCall, AppError> {
        let clients = self
            .clients
            .read()
            .map_err(|_| AppError::ConfigError("Worker registry lock poisoned".into()))?;
        let entry = clients
            .get(worker)
            .filter(|entry| entry.state == WorkerRegistrationState::Ready)
            .ok_or_else(|| unavailable_worker(worker))?;
        entry.active_calls.fetch_add(1, Ordering::AcqRel);
        Ok(ActiveWorkerCall(entry.active_calls.clone()))
    }

    pub(crate) fn has_active_calls(&self, workers: &[String]) -> Result<bool, AppError> {
        let clients = self
            .clients
            .read()
            .map_err(|_| AppError::ConfigError("Worker registry lock poisoned".into()))?;
        Ok(workers
            .iter()
            .filter_map(|worker| clients.get(worker))
            .any(|entry| entry.active_calls.load(Ordering::Acquire) != 0))
    }

    pub fn agent_result_client(&self) -> Result<HttpWorkerClient, AppError> {
        self.registered_client("agent-worker", true)
    }

    fn registered_client(
        &self,
        worker: &str,
        result_only: bool,
    ) -> Result<HttpWorkerClient, AppError> {
        self.clients
            .read()
            .map_err(|_| AppError::ConfigError("Worker registry lock poisoned".into()))?
            .get(worker)
            .filter(|entry| {
                entry.state == WorkerRegistrationState::Ready
                    || (result_only && entry.state == WorkerRegistrationState::Stopping)
            })
            .map(|entry| entry.client.clone())
            .ok_or_else(|| unavailable_worker(worker))
    }

    pub(crate) fn is_available(&self, worker: &str) -> bool {
        self.core_workers.contains(worker) || self.client(worker).is_ok()
    }

    pub fn agent_token_matches(&self, provided: Option<&str>) -> bool {
        let Some(provided) = provided else {
            return false;
        };
        self.clients
            .read()
            .expect("Worker registry lock poisoned")
            .get("agent-worker")
            .is_some_and(|entry| {
                entry.state != WorkerRegistrationState::Starting
                    && a4n_worker_runtime::worker_token_matches(
                        entry.token.as_bytes(),
                        provided.as_bytes(),
                    )
            })
    }

    pub(crate) async fn start(&self, workers: &[String]) -> Result<(), String> {
        let mut processes = self.processes.lock().await;
        self.ensure_host_running()?;
        for name in workers
            .iter()
            .filter(|name| !self.core_workers.contains(*name))
        {
            let slot = processes.entry(name.clone()).or_default();
            slot.desired = true;
            self.ensure_running(name, slot).await?;
        }
        Ok(())
    }

    pub(crate) fn ensure_host_running(&self) -> Result<(), String> {
        if self.shutting_down.load(Ordering::Acquire) {
            return Err("Host is shutting down".into());
        }
        Ok(())
    }

    pub(crate) async fn stop(&self, workers: &[String]) -> Result<(), String> {
        let mut processes = self.processes.lock().await;
        let mut failures = Vec::new();
        for name in workers {
            if let Some(slot) = processes.get_mut(name) {
                slot.desired = false;
                match self.stop_slot(name, slot).await {
                    Ok(()) => {
                        processes.remove(name);
                    }
                    Err(error) => failures.push(error),
                }
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join("; "))
        }
    }

    pub(crate) async fn shutdown(&self) -> Result<(), String> {
        self.shutting_down.store(true, Ordering::Release);
        let workers = self
            .processes
            .lock()
            .await
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        self.stop(&workers).await
    }

    pub(crate) fn supervise(self: &Arc<Self>) {
        let registry = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                let Some(registry) = registry.upgrade() else {
                    return;
                };
                if registry.shutting_down.load(Ordering::Acquire) {
                    return;
                }
                let mut processes = registry.processes.lock().await;
                for (name, slot) in processes.iter_mut() {
                    let result = if slot.desired {
                        registry.ensure_running(name, slot).await
                    } else {
                        registry.stop_slot(name, slot).await
                    };
                    if let Err(error) = result {
                        tracing::error!(worker = %name, %error, "Worker process supervision failed");
                    }
                }
                processes.retain(|_, slot| slot.desired || slot.child.is_some());
            }
        });
    }

    fn revoke(&self, name: &str) {
        self.clients
            .write()
            .expect("Worker registry lock poisoned")
            .remove(name);
    }
}

fn unavailable_worker(worker: &str) -> AppError {
    AppError::InvalidState {
        current: format!("capability Worker {worker} is unavailable"),
        operation: "invoke capability application port".into(),
    }
}

#[cfg(test)]
mod tests;
