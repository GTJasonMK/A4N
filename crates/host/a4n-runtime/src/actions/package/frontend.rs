use a4n_api_contract::package::{PackageHostState, PackageInstallationState, PackageOverview};
use a4n_error::AppError;
use a4n_process_catalog::{
    BUILTIN_PACKAGE_ROOT, PackageStore, SignedFrontendModule, capability_frontend_modules,
};
use serde::Serialize;

use crate::AppState;

#[derive(Serialize)]
pub struct FrontendModuleManifest {
    schema_version: u32,
    modules: Vec<FrontendModuleEntry>,
}

#[derive(Serialize)]
struct FrontendModuleEntry {
    module_id: String,
    package_id: String,
    routes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    settings_tab: Option<String>,
    manifest_sha256: String,
}

fn package_is_enabled(package: &PackageOverview) -> bool {
    package.installation == PackageInstallationState::Installed
        && package.host_state == PackageHostState::Enabled
}

pub async fn frontend_module_manifest(
    state: &AppState,
) -> Result<FrontendModuleManifest, AppError> {
    let overview = state.package_read_application().overview().await?;
    let store = PackageStore::new(state.data_dir());
    let installed = tokio::task::spawn_blocking(move || store.load_lock())
        .await
        .map_err(|error| AppError::Internal(error.into()))?
        .map_err(AppError::ConfigError)?;
    let modules = capability_frontend_modules()
        .map_err(AppError::ConfigError)?
        .iter()
        .filter_map(|module| {
            let entry = installed.as_ref()?.packages.iter().find(|entry| {
                entry.id == module.package_id && entry.root != BUILTIN_PACKAGE_ROOT
            })?;
            if !overview.iter().any(|package| {
                package.package_id.as_str() == module.package_id && package_is_enabled(package)
            }) {
                return None;
            }
            Some(FrontendModuleEntry {
                module_id: module.id.clone(),
                package_id: module.package_id.clone(),
                routes: module.routes.clone(),
                settings_tab: module.settings_tab.clone(),
                manifest_sha256: entry.manifest_sha256.clone(),
            })
        })
        .collect();
    Ok(FrontendModuleManifest {
        schema_version: 3,
        modules,
    })
}

pub async fn read_frontend_module(
    state: &AppState,
    module_id: &str,
    manifest_sha256: &str,
) -> Result<SignedFrontendModule, AppError> {
    let module = capability_frontend_modules()
        .map_err(AppError::ConfigError)?
        .into_iter()
        .find(|module| module.id == module_id)
        .ok_or_else(|| AppError::NotFound("未知能力模块".into()))?;
    let overview = state.package_read_application().overview().await?;
    if !overview.iter().any(|package| {
        package.package_id.as_str() == module.package_id && package_is_enabled(package)
    }) {
        return Err(AppError::NotFound("能力模块尚未启用".into()));
    }
    let store = PackageStore::new(state.data_dir());
    let manifest_sha256 = manifest_sha256.to_owned();
    tokio::task::spawn_blocking(move || {
        store.read_signed_frontend_module(&module, &manifest_sha256)
    })
    .await
    .map_err(|error| AppError::Internal(error.into()))?
    .map_err(|error| {
        tracing::warn!(module_id, %error, "读取能力模块失败");
        AppError::ConfigError("已安装能力模块校验失败".into())
    })?
    .ok_or_else(|| AppError::NotFound("请求的能力模块清单尚未安装".into()))
}
