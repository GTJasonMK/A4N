use crate::routes::{agents::AgentRegistry, page_sessions::PageSessionRegistry};
use a4n_config::app_config::AppConfig;
use a4n_config::{
    optional_non_empty_env_string, required_non_empty_env_string, validate_postgres_database_url,
};
use a4n_error::AppError;
use a4n_runtime::host_api::auth_records::{self, BootstrapAdmin};
use a4n_runtime::{RuntimeProfile, RuntimeRole};
use a4n_storage::paths::AppPaths;
use std::net::SocketAddr;
use std::sync::Arc;

const DEFAULT_CONTROL_ADDR: &str = "127.0.0.1:18080";

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub database_url: String,
    pub jwt_secret: String,
    pub bind_addr: SocketAddr,
    pub bootstrap_admin: Option<BootstrapAdmin>,
}

impl ServerConfig {
    pub fn from_env() -> Result<Self, AppError> {
        let database_url = required_non_empty_env_string("A4N_DATABASE_URL")?;
        validate_postgres_database_url("A4N_DATABASE_URL", &database_url)?;

        let jwt_secret = required_non_empty_env_string("A4N_JWT_SECRET")?;
        let bind_addr =
            parse_control_addr(optional_non_empty_env_string("A4N_CONTROL_ADDR")?.as_deref())?;
        let bootstrap_admin = BootstrapAdmin::from_env()?;

        Ok(Self {
            database_url,
            jwt_secret,
            bind_addr,
            bootstrap_admin,
        })
    }
}

fn parse_control_addr(value: Option<&str>) -> Result<SocketAddr, AppError> {
    value
        .unwrap_or(DEFAULT_CONTROL_ADDR)
        .parse()
        .map_err(|error| AppError::ConfigError(format!("A4N_CONTROL_ADDR 无效: {error}")))
}

#[derive(Clone)]
pub struct ServerState {
    runtime: Arc<a4n_runtime::AppState>,
    agents: AgentRegistry,
    page_sessions: PageSessionRegistry,
}

impl ServerState {
    pub async fn new(config: ServerConfig) -> Result<Self, AppError> {
        let bootstrap_admin = config.bootstrap_admin.clone();
        let app_config = config.into_app_config()?;
        AppPaths::new(
            app_config.data_dir.clone(),
            app_config.cache_dir.clone(),
            app_config.temp_dir.clone(),
            app_config.log_dir.clone(),
        )
        .ensure_dirs()
        .map_err(AppError::Io)?;
        let runtime_profile = runtime_profile_for_server_host()?;
        let runtime = Arc::new(
            a4n_host_assembly::initialize_runtime(app_config, runtime_profile, RuntimeRole::Host)
                .await?,
        );
        crate::install_agent_host_dispatcher(&runtime)?;
        let bootstrap = bootstrap_admin.as_ref().map(BootstrapAdmin::credentials);
        auth_records::require_existing_user_or_bootstrap_admin(runtime.as_ref(), bootstrap).await?;

        Ok(Self {
            runtime,
            agents: AgentRegistry::new(),
            page_sessions: PageSessionRegistry::new(),
        })
    }

    pub fn runtime(&self) -> &a4n_runtime::AppState {
        self.runtime.as_ref()
    }

    pub(crate) fn agents(&self) -> &AgentRegistry {
        &self.agents
    }

    pub(crate) fn page_sessions(&self) -> &PageSessionRegistry {
        &self.page_sessions
    }

    pub(crate) fn agent_worker_token_matches(&self, provided: Option<&str>) -> bool {
        self.runtime.package_workers().agent_token_matches(provided)
    }

    pub(crate) fn from_runtime(runtime: a4n_runtime::AppState) -> Self {
        let runtime = Arc::new(runtime);
        Self {
            runtime,
            agents: AgentRegistry::new(),
            page_sessions: PageSessionRegistry::new(),
        }
    }
}

fn runtime_profile_for_server_host() -> Result<RuntimeProfile, AppError> {
    let configured = RuntimeProfile::configured_from_env()?;
    #[cfg(not(feature = "embedded-capabilities"))]
    if configured.is_none() {
        tracing::info!(
            runtime_profile = RuntimeProfile::Sidecar.as_str(),
            "server host built without embedded capabilities; defaulting to sidecar profile"
        );
    }
    Ok(configured.unwrap_or_else(RuntimeProfile::default_for_build))
}

impl ServerConfig {
    fn into_app_config(self) -> Result<AppConfig, AppError> {
        let mut config = a4n_config::app_config_from_env()?;
        config.database_url = self.database_url;
        config.security.jwt_secret = Some(self.jwt_secret);
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_address_uses_the_internal_default_without_web_fallback() {
        assert_eq!(
            parse_control_addr(None).unwrap(),
            "127.0.0.1:18080".parse::<SocketAddr>().unwrap()
        );
        assert_eq!(
            parse_control_addr(Some("127.0.0.1:19080")).unwrap(),
            "127.0.0.1:19080".parse::<SocketAddr>().unwrap()
        );
        assert!(parse_control_addr(Some("not-an-address")).is_err());
    }

    #[test]
    fn core_configuration_does_not_require_an_uninstalled_agent_credential() {
        const CHILD: &str = "A4N_TEST_OPTIONAL_AGENT_CREDENTIAL";
        if let Ok(expected) = std::env::var(CHILD) {
            let config = ServerConfig::from_env().unwrap();
            assert_eq!(config.bind_addr, "127.0.0.1:18080".parse().unwrap());
            println!("A4N_OPTIONAL_AGENT_CONFIG_VALIDATED:{expected}");
            return;
        }
        for expected in ["missing", "configured"] {
            let mut command = std::process::Command::new(std::env::current_exe().unwrap());
            command.env_clear()
                .env(CHILD, expected)
                .env("A4N_DATABASE_URL", "postgres://fixture:fixture@127.0.0.1:1/fixture")
                .env("A4N_JWT_SECRET", "test-only-jwt-secret")
                .args(["--exact", "state::tests::core_configuration_does_not_require_an_uninstalled_agent_credential", "--nocapture"]);
            if expected == "configured" {
                command.env("A4N_AGENT_WORKER_TOKEN", "test-worker-token");
            }
            let output = command.output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(
                String::from_utf8_lossy(&output.stdout)
                    .contains(&format!("A4N_OPTIONAL_AGENT_CONFIG_VALIDATED:{expected}"))
            );
        }
    }
}
