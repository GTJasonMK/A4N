use super::config::{ManagedServiceConfig, ServiceMode};
use super::errors::ServiceManagerError;
use super::health::http_health;
use super::integrity::BinaryIntegrityVerifier;
use super::process::ManagedSidecarProcess;
use a4n_process_catalog::{ProcessMetadata, process_catalog_entry};
use a4n_service_protocol::{SIDECAR_CONNECT_TIMEOUT, SIDECAR_HEALTH_TIMEOUT, ServiceHealth};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, RwLock as SyncRwLock};
use std::time::UNIX_EPOCH;
use tokio::sync::{RwLock, watch};

pub(crate) type HttpClientFactory =
    Arc<dyn Fn() -> Result<reqwest::Client, String> + Send + Sync + 'static>;

pub struct ServiceConnection {
    pub url: String,
    pub auth_token: Option<String>,
    pub client_factory: HttpClientFactory,
}

#[derive(Clone, PartialEq, Eq)]
struct RemoteFileFingerprint {
    modified: (u64, u32),
    length: u64,
    digest: [u8; 32],
}

#[derive(Clone, PartialEq, Eq)]
struct RemoteClientFingerprint {
    ca_cert: Option<RemoteFileFingerprint>,
    client_cert: Option<RemoteFileFingerprint>,
    client_key: Option<RemoteFileFingerprint>,
}

struct CachedRemoteClient {
    fingerprint: RemoteClientFingerprint,
    client: reqwest::Client,
}

pub struct ServiceManager {
    configs: SyncRwLock<HashMap<String, Arc<ManagedServiceConfig>>>,
    client: reqwest::Client,
    capability_client: reqwest::Client,
    remote_client_factories: Mutex<HashMap<String, (Arc<ManagedServiceConfig>, HttpClientFactory)>>,
    integrity: Option<BinaryIntegrityVerifier>,
    process_statuses:
        RwLock<HashMap<String, watch::Receiver<super::process::ManagedSidecarStatus>>>,
}

impl std::fmt::Debug for ServiceManager {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ServiceManager")
            .field("configs", &self.configs)
            .field("integrity", &self.integrity)
            .finish_non_exhaustive()
    }
}

impl ServiceManager {
    pub fn new(configs: Vec<ManagedServiceConfig>) -> Result<Self, ServiceManagerError> {
        let mut by_name = HashMap::new();
        for config in configs {
            config.validate()?;
            if by_name
                .insert(config.name.clone(), Arc::new(config))
                .is_some()
            {
                return Err(ServiceManagerError::InvalidConfig(
                    "duplicate service name".to_string(),
                ));
            }
        }
        let client = reqwest::Client::builder()
            .connect_timeout(SIDECAR_CONNECT_TIMEOUT)
            .timeout(SIDECAR_HEALTH_TIMEOUT)
            .build()
            .map_err(|err| {
                ServiceManagerError::InvalidConfig(format!(
                    "service health HTTP client init failed: {err}"
                ))
            })?;
        let capability_client = reqwest::Client::builder()
            .connect_timeout(SIDECAR_CONNECT_TIMEOUT)
            .build()
            .map_err(|err| {
                ServiceManagerError::InvalidConfig(format!(
                    "capability HTTP client init failed: {err}"
                ))
            })?;
        Ok(Self {
            configs: SyncRwLock::new(by_name),
            client,
            capability_client,
            remote_client_factories: Mutex::new(HashMap::new()),
            integrity: BinaryIntegrityVerifier::from_env()?,
            process_statuses: RwLock::new(HashMap::new()),
        })
    }

    pub fn config(&self, name: &str) -> Result<Arc<ManagedServiceConfig>, ServiceManagerError> {
        self.configs
            .read()
            .map_err(|_| {
                ServiceManagerError::InvalidConfig("service configuration lock is poisoned".into())
            })?
            .get(name)
            .cloned()
            .ok_or_else(|| ServiceManagerError::UnknownService(name.to_string()))
    }

    pub fn configs(&self) -> Vec<ManagedServiceConfig> {
        let mut configs = self
            .configs
            .read()
            .expect("service configuration lock is poisoned")
            .values()
            .map(|config| config.as_ref().clone())
            .collect::<Vec<_>>();
        configs.sort_by(|left, right| left.name.cmp(&right.name));
        configs
    }

    /// Return normalized metadata for either a capability sidecar or a
    /// stateful worker. Metadata is catalog-owned and does not require the
    /// process to be present in this manager's active configuration.
    pub fn process_metadata(&self, name: &str) -> Result<ProcessMetadata, ServiceManagerError> {
        process_catalog_entry(name)
            .ok_or_else(|| ServiceManagerError::UnknownService(name.to_string()))
    }

    pub fn verify_bundled_binary(
        &self,
        name: &str,
        binary: &std::path::Path,
    ) -> Result<(), ServiceManagerError> {
        if let Some(verifier) = &self.integrity {
            verifier.verify(name, binary)?;
        }
        Ok(())
    }

    pub fn auth_token(&self, name: &str) -> Result<Option<String>, ServiceManagerError> {
        configured_auth_token(self.config(name)?.as_ref())
    }

    /// Replace one stopped service; callers retain immutable snapshots for in-flight requests.
    pub async fn configure(&self, config: ManagedServiceConfig) -> Result<(), ServiceManagerError> {
        config.validate()?;
        let statuses = self.process_statuses.write().await;
        if statuses.get(&config.name).is_some_and(|status| {
            !matches!(
                status.borrow().state,
                super::process::ManagedSidecarState::Stopped
                    | super::process::ManagedSidecarState::CircuitOpen
            )
        }) {
            return Err(ServiceManagerError::InvalidConfig(format!(
                "service {} must stop before reconfiguration",
                config.name
            )));
        }
        let mut configs = self.configs.write().map_err(|_| {
            ServiceManagerError::InvalidConfig("service configuration lock is poisoned".into())
        })?;
        let entry = configs
            .get_mut(&config.name)
            .ok_or_else(|| ServiceManagerError::UnknownService(config.name.clone()))?;
        self.remote_client_factories
            .lock()
            .map_err(|_| {
                ServiceManagerError::InvalidConfig(
                    "remote HTTP client cache lock is poisoned".into(),
                )
            })?
            .remove(&config.name);
        *entry = Arc::new(config);
        Ok(())
    }

    pub fn connection_for(
        &self,
        config: &Arc<ManagedServiceConfig>,
    ) -> Result<ServiceConnection, ServiceManagerError> {
        let client_factory: HttpClientFactory = match config.mode {
            ServiceMode::Remote => {
                let mut factories = self.remote_client_factories.lock().map_err(|_| {
                    ServiceManagerError::InvalidConfig(
                        "remote HTTP client cache lock is poisoned".into(),
                    )
                })?;
                let factory = match factories.get(&config.name) {
                    Some((previous, factory)) if Arc::ptr_eq(previous, config) => factory.clone(),
                    _ => {
                        let factory = remote_client_factory(config.as_ref().clone());
                        factories.insert(config.name.clone(), (config.clone(), factory.clone()));
                        factory
                    }
                };
                factory
            }
            ServiceMode::Sidecar => {
                let client = self.capability_client.clone();
                Arc::new(move || Ok(client.clone()))
            }
            ServiceMode::Disabled => {
                return Err(ServiceManagerError::CapabilityDisabled(config.name.clone()));
            }
            _ => {
                return Err(ServiceManagerError::InvalidConfig(format!(
                    "service {} does not use HTTP transport",
                    config.name
                )));
            }
        };
        Ok(ServiceConnection {
            url: config.url.clone().ok_or_else(|| {
                ServiceManagerError::InvalidConfig(format!("service {} has no URL", config.name))
            })?,
            auth_token: configured_auth_token(config)?,
            client_factory,
        })
    }

    /// Build a capability client factory that reloads changed remote TLS material
    /// at request boundaries, while keeping local sidecars on one pool.
    pub fn capability_http_client_factory(
        &self,
        name: &str,
    ) -> Result<HttpClientFactory, ServiceManagerError> {
        Ok(self.connection_for(&self.config(name)?)?.client_factory)
    }

    pub async fn health(&self, name: &str) -> Result<ServiceHealth, ServiceManagerError> {
        let config = self.config(name)?;
        match config.mode {
            ServiceMode::Embedded => config.embedded_health(),
            ServiceMode::Disabled => {
                Err(ServiceManagerError::CapabilityDisabled(config.name.clone()))
            }
            ServiceMode::Remote => self.http_health(&config).await,
            ServiceMode::Sidecar => {
                let token = configured_auth_token(&config)?;
                http_health(&self.client, &config, token.as_deref()).await
            }
        }
    }

    pub async fn process_status(
        &self,
        name: &str,
    ) -> Result<Option<super::process::ManagedSidecarStatus>, ServiceManagerError> {
        self.config(name)?;
        Ok(self
            .process_statuses
            .read()
            .await
            .get(name)
            .map(|status| status.borrow().clone()))
    }

    pub async fn start_sidecar(
        &self,
        name: &str,
    ) -> Result<ManagedSidecarProcess, ServiceManagerError> {
        let mut process_statuses = self.process_statuses.write().await;
        let config = self.config(name)?.as_ref().clone();
        if config.mode != ServiceMode::Sidecar {
            return Err(ServiceManagerError::InvalidConfig(format!(
                "service {} is not configured as sidecar",
                config.name
            )));
        }
        config.validate()?;
        if let Some(status) = process_statuses.get(&config.name)
            && !matches!(
                status.borrow().state,
                super::process::ManagedSidecarState::Stopped
                    | super::process::ManagedSidecarState::CircuitOpen
            )
        {
            return Err(ServiceManagerError::InvalidConfig(format!(
                "service {} is already managed",
                config.name
            )));
        }
        let process =
            ManagedSidecarProcess::start(config, self.client.clone(), self.integrity.clone())
                .await?;
        process_statuses.insert(
            process.service_name().to_string(),
            process.status_receiver(),
        );
        Ok(process)
    }

    async fn http_health(
        &self,
        config: &ManagedServiceConfig,
    ) -> Result<ServiceHealth, ServiceManagerError> {
        let (client, token) = build_remote_client(config, true)?;
        http_health(&client, config, token.as_deref()).await
    }
}

fn remote_client_factory(config: ManagedServiceConfig) -> HttpClientFactory {
    let cache = Arc::new(Mutex::new(None));
    Arc::new(move || refresh_remote_client_cache(&cache, &config))
}

#[cfg(test)]
mod configuration_tests {
    use super::*;
    use crate::ManagedSidecarState;

    #[tokio::test]
    async fn configuration_replacement_keeps_in_flight_snapshots_immutable() {
        let manager = ServiceManager::new(vec![ManagedServiceConfig::sidecar(
            "media",
            "binary-v1",
            "http://127.0.0.1:9001",
        )])
        .unwrap();
        let original = manager.config("media").unwrap();
        manager
            .configure(ManagedServiceConfig::sidecar(
                "media",
                "binary-v2",
                "http://127.0.0.1:9002",
            ))
            .await
            .unwrap();
        assert_eq!(original.url.as_deref(), Some("http://127.0.0.1:9001"));
        let current = manager.config("media").unwrap();
        assert_eq!(current.url.as_deref(), Some("http://127.0.0.1:9002"));
        assert!(!Arc::ptr_eq(&original, &current));
        assert!(
            manager
                .configure(ManagedServiceConfig::disabled("unknown"))
                .await
                .is_err()
        );
        assert!(manager.config("unknown").is_err());
    }

    #[tokio::test]
    async fn owned_service_must_finish_stopping_before_configuration_changes() {
        let manager = ServiceManager::new(vec![ManagedServiceConfig::sidecar(
            "media",
            "binary-v1",
            "http://127.0.0.1:9001",
        )])
        .unwrap();
        let original = manager.config("media").unwrap();
        let (sender, receiver) = watch::channel(super::super::process::ManagedSidecarStatus {
            state: ManagedSidecarState::Running,
            pid: Some(123),
        });
        manager
            .process_statuses
            .write()
            .await
            .insert("media".into(), receiver);
        assert!(
            manager
                .configure(ManagedServiceConfig::disabled("media"))
                .await
                .is_err()
        );
        assert!(Arc::ptr_eq(&original, &manager.config("media").unwrap()));
        sender
            .send(super::super::process::ManagedSidecarStatus {
                state: ManagedSidecarState::Stopped,
                pid: None,
            })
            .unwrap();
        manager
            .configure(ManagedServiceConfig::disabled("media"))
            .await
            .unwrap();
        assert_eq!(manager.config("media").unwrap().mode, ServiceMode::Disabled);
    }

    #[tokio::test]
    async fn remote_client_pool_is_reused_until_its_configuration_is_replaced() {
        let manager = ServiceManager::new(vec![ManagedServiceConfig::remote(
            "llm",
            "http://127.0.0.1:9001",
        )])
        .unwrap();
        let config = manager.config("llm").unwrap();
        let first = manager.connection_for(&config).unwrap();
        let second = manager.connection_for(&config).unwrap();
        assert!(Arc::ptr_eq(&first.client_factory, &second.client_factory));
        manager
            .configure(ManagedServiceConfig::remote("llm", "http://127.0.0.1:9002"))
            .await
            .unwrap();
        let current = manager
            .connection_for(&manager.config("llm").unwrap())
            .unwrap();
        assert_eq!(current.url, "http://127.0.0.1:9002");
        assert!(!Arc::ptr_eq(&first.client_factory, &current.client_factory));
    }
}

fn refresh_remote_client_cache(
    cache: &Mutex<Option<CachedRemoteClient>>,
    config: &ManagedServiceConfig,
) -> Result<reqwest::Client, String> {
    let fingerprint = remote_client_fingerprint(config)?;
    let mut cached = cache
        .lock()
        .map_err(|_| "remote HTTP client cache lock is poisoned".to_string())?;
    if let Some(entry) = cached.as_ref()
        && entry.fingerprint == fingerprint
    {
        return Ok(entry.client.clone());
    }

    let (client, _) = build_remote_client(config, false).map_err(|error| error.to_string())?;
    *cached = Some(CachedRemoteClient {
        fingerprint,
        client: client.clone(),
    });
    Ok(client)
}

fn remote_client_fingerprint(
    config: &ManagedServiceConfig,
) -> Result<RemoteClientFingerprint, String> {
    Ok(RemoteClientFingerprint {
        ca_cert: fingerprint_file(config.remote_security.ca_cert_path.as_deref())?,
        client_cert: fingerprint_file(config.remote_security.client_cert_path.as_deref())?,
        client_key: fingerprint_file(config.remote_security.client_key_path.as_deref())?,
    })
}

fn fingerprint_file(path: Option<&Path>) -> Result<Option<RemoteFileFingerprint>, String> {
    let Some(path) = path else {
        return Ok(None);
    };
    let bytes = std::fs::read(path)
        .map_err(|_| "remote TLS certificate material is unavailable".to_string())?;
    let metadata = std::fs::metadata(path)
        .map_err(|_| "remote TLS certificate material is unavailable".to_string())?;
    let modified = metadata
        .modified()
        .map_err(|_| "remote TLS certificate material timestamp is unavailable".to_string())?
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "remote TLS certificate material timestamp is invalid".to_string())?;
    Ok(Some(RemoteFileFingerprint {
        modified: (modified.as_secs(), modified.subsec_nanos()),
        length: metadata.len(),
        digest: Sha256::digest(bytes).into(),
    }))
}

fn build_remote_client(
    config: &ManagedServiceConfig,
    health_client: bool,
) -> Result<(reqwest::Client, Option<String>), ServiceManagerError> {
    let security = &config.remote_security;
    let mut builder = reqwest::Client::builder().connect_timeout(SIDECAR_CONNECT_TIMEOUT);
    if health_client {
        builder = builder.timeout(SIDECAR_HEALTH_TIMEOUT);
    }

    if let Some(path) = security.ca_cert_path.as_ref() {
        let pem = std::fs::read(path).map_err(|_| {
            ServiceManagerError::InvalidConfig(format!(
                "remote service {} CA certificate is unavailable",
                config.name
            ))
        })?;
        let certificate = reqwest::Certificate::from_pem(&pem).map_err(|_| {
            ServiceManagerError::InvalidConfig(format!(
                "remote service {} CA certificate is invalid",
                config.name
            ))
        })?;
        builder = builder.add_root_certificate(certificate);
    }

    if security.has_client_identity() {
        let cert = std::fs::read(
            security
                .client_cert_path
                .as_ref()
                .expect("validated client certificate path"),
        )
        .map_err(|_| {
            ServiceManagerError::InvalidConfig(format!(
                "remote service {} client certificate is unavailable",
                config.name
            ))
        })?;
        let key = std::fs::read(
            security
                .client_key_path
                .as_ref()
                .expect("validated client key path"),
        )
        .map_err(|_| {
            ServiceManagerError::InvalidConfig(format!(
                "remote service {} client key is unavailable",
                config.name
            ))
        })?;
        let identity = reqwest::Identity::from_pkcs8_pem(&cert, &key).map_err(|_| {
            ServiceManagerError::InvalidConfig(format!(
                "remote service {} client TLS identity is invalid",
                config.name
            ))
        })?;
        builder = builder.identity(identity);
    }

    let token = configured_auth_token(config)?;

    let client = builder.build().map_err(|_| {
        ServiceManagerError::InvalidConfig(format!(
            "remote service {} HTTP client initialization failed",
            config.name
        ))
    })?;
    Ok((client, token))
}

pub(crate) fn configured_auth_token(
    config: &ManagedServiceConfig,
) -> Result<Option<String>, ServiceManagerError> {
    let env_name = config
        .remote_security
        .auth_token_env
        .as_deref()
        .or_else(|| {
            config
                .env
                .contains_key(a4n_service_protocol::SIDECAR_AUTH_TOKEN_ENV)
                .then_some(a4n_service_protocol::SIDECAR_AUTH_TOKEN_ENV)
        });
    let Some(env_name) = env_name else {
        return Ok(None);
    };
    let value = match config.env.get(env_name) {
        Some(value) => value.clone(),
        None => std::env::var(env_name).map_err(|_| {
            ServiceManagerError::InvalidConfig(format!(
                "service {} credential environment is unavailable",
                config.name
            ))
        })?,
    };
    let value = value.trim();
    if value.is_empty() {
        return Err(ServiceManagerError::InvalidConfig(format!(
            "service {} credential environment is empty",
            config.name
        )));
    }
    Ok(Some(value.to_string()))
}

#[cfg(test)]
mod tests {
    use super::fingerprint_file;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn remote_tls_fingerprint_detects_same_length_content_rotation() {
        let path = std::env::temp_dir().join(format!(
            "a4n-remote-tls-fingerprint-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock should be after epoch")
                .as_nanos()
        ));
        std::fs::write(&path, b"aaaa").expect("fingerprint fixture should be written");
        let before = fingerprint_file(Some(&path))
            .expect("initial TLS fingerprint should be readable")
            .expect("configured TLS file should have a fingerprint");

        std::fs::write(&path, b"bbbb").expect("rotated TLS fixture should be written");
        let after = fingerprint_file(Some(&path))
            .expect("rotated TLS fingerprint should be readable")
            .expect("configured TLS file should retain a fingerprint");

        assert_eq!(before.length, after.length);
        assert_ne!(before.digest, after.digest);
        let _ = std::fs::remove_file(path);
    }
}
