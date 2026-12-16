use std::collections::HashSet;
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;

use a4n_config::app_config::AppConfig;
use a4n_config::{optional_non_empty_env_path, optional_non_empty_env_string};
use a4n_export_contract::EXPORT_SERVICE_NAME;
use a4n_import_contract::IMPORT_SERVICE_NAME;
use a4n_process_catalog::ServiceCatalogEntry;
use a4n_rag_sidecar_contract::{RAG_MANAGED_QDRANT_ENV, RAG_QDRANT_BINARY_ENV, RAG_SERVICE_NAME};
use a4n_service_manager::{
    ManagedServiceConfig, RemoteSecurityConfig, RequiredExternalBinary, ServiceManager,
    is_loopback_http_url,
};
use a4n_service_protocol::{
    EMBEDDING_LOCAL_SERVICE_NAME, PROMPT_SERVICE_NAME, SIDECAR_AUTH_TOKEN_ENV,
};

use crate::state::RuntimeProfile;

use super::binaries::{sidecar_binary_path, sidecar_executable_name};
use super::environment::{apply_common_sidecar_env, apply_embedding_runtime_env};
use super::specs::{
    MANAGED_SIDECARS_ENV, SIDECAR_BIN_DIR_ENV, capability_service_names, managed_sidecars_enabled,
    parse_sidecar_addr_env, sidecar_url_from_spec,
};

pub(crate) fn runtime_service_manager(profile: RuntimeProfile) -> Result<ServiceManager, String> {
    ServiceManager::new(runtime_service_configs(profile)).map_err(|err| err.to_string())
}

pub(super) fn runtime_service_configs(profile: RuntimeProfile) -> Vec<ManagedServiceConfig> {
    match profile {
        RuntimeProfile::Full => capability_service_names()
            .into_iter()
            .map(ManagedServiceConfig::embedded)
            .collect(),
        RuntimeProfile::Minimal => capability_service_names()
            .into_iter()
            .map(|name| {
                if matches!(
                    name.as_str(),
                    PROMPT_SERVICE_NAME | IMPORT_SERVICE_NAME | EXPORT_SERVICE_NAME
                ) {
                    ManagedServiceConfig::embedded(name)
                } else {
                    ManagedServiceConfig::disabled(name)
                }
            })
            .collect(),
        RuntimeProfile::Sidecar => capability_service_names()
            .into_iter()
            .map(ManagedServiceConfig::disabled)
            .collect(),
    }
}

fn installed_service_names(config: &AppConfig) -> Result<HashSet<String>, String> {
    Ok(
        a4n_process_catalog::selected_service_names_for_installation(&config.data_dir)?
            .unwrap_or_else(|| capability_service_names().into_iter().collect()),
    )
}

fn installed_service_binary(
    config: &AppConfig,
    spec: &ServiceCatalogEntry,
) -> Result<Option<PathBuf>, String> {
    match a4n_process_catalog::PackageStore::new(&config.data_dir).resolve_binary(&spec.launcher)? {
        Some(binary) => Ok(Some(binary)),
        None => sidecar_binary_path(&spec.launcher),
    }
}

pub(crate) async fn refresh_installed_services(
    profile: RuntimeProfile,
    config: &AppConfig,
    manager: &ServiceManager,
    services: &[String],
    local_qdrant_enabled: bool,
) -> Result<(), String> {
    if !profile.uses_sidecars() || services.is_empty() {
        return Ok(());
    }
    let installed = installed_service_names(config)?;
    let managed = managed_sidecars_enabled()?;
    let mut reserved = HashSet::new();
    for service in services {
        if !installed.contains(service) {
            return Err(format!("service {service} 的能力包尚未安装"));
        }
        let current = manager.config(service).map_err(|error| error.to_string())?;
        let spec = a4n_process_catalog::service_catalog_entry_ref(service)
            .ok_or_else(|| format!("未知 capability service: {service}"))?
            .clone();
        let mut next = match current.mode {
            a4n_service_manager::ServiceMode::Sidecar => {
                let binary = installed_service_binary(config, &spec)?
                    .ok_or_else(|| format!("已安装 service {service} 缺少程序文件"))?;
                if current.binary.as_ref() == Some(&binary) {
                    continue;
                }
                let mut next = current.as_ref().clone();
                next.binary = Some(binary);
                apply_common_sidecar_env(
                    &mut next.env,
                    config,
                    service,
                    next.binary.as_deref().unwrap(),
                )?;
                if service == EMBEDDING_LOCAL_SERVICE_NAME {
                    apply_embedding_runtime_env(
                        &mut next.env,
                        next.binary.as_deref().unwrap(),
                        config,
                    )?;
                }
                next
            }
            a4n_service_manager::ServiceMode::Disabled if managed => {
                let binary = installed_service_binary(config, &spec)?;
                managed_sidecar_service(spec, config, &mut reserved, binary)?
            }
            a4n_service_manager::ServiceMode::Disabled => remote_service(spec)?,
            a4n_service_manager::ServiceMode::Remote => continue,
            a4n_service_manager::ServiceMode::Embedded => {
                return Err(format!("sidecar profile 不允许 embedded service {service}"));
            }
        };
        if service == RAG_SERVICE_NAME
            && next.mode == a4n_service_manager::ServiceMode::Sidecar
            && !next.env.contains_key("A4N_QDRANT_URL")
        {
            if !local_qdrant_enabled {
                return Err("请先安装并启用本机 Qdrant 功能包，或配置外部 Qdrant".into());
            }
            if optional_non_empty_env_string(RAG_MANAGED_QDRANT_ENV)
                .map_err(|error| error.to_string())?
                .as_deref()
                == Some("0")
            {
                return Err("当前启动参数禁用了本机 Qdrant".into());
            }
            next.required_external_binary = Some(RequiredExternalBinary {
                name: "qdrant",
                path_env: RAG_QDRANT_BINARY_ENV,
            });
            next.startup_timeout_ms = 20_000;
        }
        manager
            .configure(next)
            .await
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

pub(super) fn managed_sidecar_service(
    spec: ServiceCatalogEntry,
    app_config: &AppConfig,
    reserved_addrs: &mut HashSet<SocketAddr>,
    binary: Option<PathBuf>,
) -> Result<ManagedServiceConfig, String> {
    let executable = sidecar_executable_name(&spec.launcher);
    let binary = binary.ok_or_else(|| {
        format!(
            "{MANAGED_SIDECARS_ENV}=1 需要可执行 sidecar launcher，但未找到 {}；请设置 {SIDECAR_BIN_DIR_ENV} 或使用发布包 bin",
            executable
        )
    })?;
    let configured_addr =
        optional_non_empty_env_string(&spec.addr_env).map_err(|error| error.to_string())?;
    let addr = match configured_addr.as_deref() {
        Some(value) => parse_sidecar_addr_env(&spec.addr_env, Some(value), &spec.default_addr)?,
        None => reserve_managed_loopback_addr(reserved_addrs)?.to_string(),
    };
    let mut config = ManagedServiceConfig::sidecar(&spec.name, binary, format!("http://{addr}"));
    config.env.insert(spec.addr_env.clone(), addr);
    config.env.insert(
        SIDECAR_AUTH_TOKEN_ENV.to_string(),
        uuid::Uuid::new_v4().simple().to_string(),
    );
    apply_common_sidecar_env(
        &mut config.env,
        app_config,
        &spec.name,
        config.binary.as_deref().unwrap(),
    )?;
    if spec.name == EMBEDDING_LOCAL_SERVICE_NAME {
        apply_embedding_runtime_env(
            &mut config.env,
            config.binary.as_deref().unwrap(),
            app_config,
        )?;
    }
    Ok(config)
}

pub(super) fn reserve_managed_loopback_addr(
    reserved_addrs: &mut HashSet<SocketAddr>,
) -> Result<SocketAddr, String> {
    // ponytail: pre-bind then release keeps the existing Command-based launcher; use held
    // listeners/FD passing only if hostile local port races become a real deployment concern.
    loop {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|error| format!("无法为 managed sidecar 分配本地端口: {error}"))?;
        let addr = listener
            .local_addr()
            .map_err(|error| format!("无法读取 managed sidecar 本地端口: {error}"))?;
        if reserved_addrs.insert(addr) {
            return Ok(addr);
        }
    }
}

fn remote_service(spec: ServiceCatalogEntry) -> Result<ManagedServiceConfig, String> {
    if spec.local_only {
        return Err(format!(
            "service {} requires access to the Host local filesystem and must run as a managed sidecar",
            spec.name
        ));
    }
    let url = sidecar_url_from_spec(&spec)?;
    let mut remote_security = remote_security_from_env(&spec.name)?;
    if !remote_security.has_deployment_credential() && is_loopback_http_url(&url) {
        optional_non_empty_env_string(SIDECAR_AUTH_TOKEN_ENV)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| {
                format!("外部 Sidecar 缺少认证 token；请设置 {SIDECAR_AUTH_TOKEN_ENV}")
            })?;
        remote_security.auth_token_env = Some(SIDECAR_AUTH_TOKEN_ENV.to_string());
    }
    let mut config = ManagedServiceConfig::remote(spec.name, url);
    config.remote_security = remote_security;
    Ok(config)
}

fn remote_security_from_env(service: &str) -> Result<RemoteSecurityConfig, String> {
    let prefix = format!("A4N_REMOTE_{}", service.to_ascii_uppercase());
    let auth_token_env = format!("{prefix}_TOKEN");
    let auth_token_env = optional_non_empty_env_string(&auth_token_env)
        .map_err(|error| error.to_string())?
        .map(|_| auth_token_env);
    let ca_cert_path = remote_security_path(&prefix, "CA_CERT_PATH")?;
    let client_cert_path = remote_security_path(&prefix, "CLIENT_CERT_PATH")?;
    let client_key_path = remote_security_path(&prefix, "CLIENT_KEY_PATH")?;
    Ok(RemoteSecurityConfig {
        auth_token_env,
        ca_cert_path,
        client_cert_path,
        client_key_path,
    })
}

fn remote_security_path(prefix: &str, suffix: &str) -> Result<Option<std::path::PathBuf>, String> {
    optional_non_empty_env_path(&format!("{prefix}_{suffix}")).map_err(|error| error.to_string())
}
