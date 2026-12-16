//! Package declarations and persistent workload ownership.

use std::collections::HashSet;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

pub const CAPABILITY_PACKAGE_CATALOG_SCHEMA_VERSION: u32 = 3;
pub const CAPABILITY_PACKAGE_CATALOG_JSON: &str =
    include_str!("../capability-package-catalog.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityPackageKind {
    User,
    Runtime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapabilityPackage {
    pub id: String,
    pub kind: CapabilityPackageKind,
    pub required: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workflow_kinds: Vec<String>,
    pub dependencies: Vec<String>,
    pub services: Vec<String>,
    pub workers: Vec<String>,
    pub tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_binaries: Vec<String>,
    pub frontend: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapabilityPackageCatalog {
    schema_version: u32,
    packages: Vec<CapabilityPackage>,
    workload_owners: Vec<CapabilityWorkloadOwner>,
    frontend_modules: Vec<CapabilityFrontendModule>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CapabilityWorkloadOwner {
    task_kind: String,
    task_scope: Option<String>,
    target_kind: Option<String>,
    package_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapabilityFrontendModule {
    pub id: String,
    pub package_id: String,
    pub source: String,
    pub export_name: String,
    pub routes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_tab: Option<String>,
}

impl CapabilityPackageCatalog {
    pub fn packages(&self) -> &[CapabilityPackage] {
        &self.packages
    }

    pub fn frontend_modules(&self) -> &[CapabilityFrontendModule] {
        &self.frontend_modules
    }
}

pub fn capability_catalog() -> Result<&'static CapabilityPackageCatalog, String> {
    static CATALOG: OnceLock<Result<CapabilityPackageCatalog, String>> = OnceLock::new();
    CATALOG
        .get_or_init(load_catalog)
        .as_ref()
        .map_err(Clone::clone)
}

pub fn capability_package_catalog() -> Result<Vec<CapabilityPackage>, String> {
    Ok(capability_catalog()?.packages().to_vec())
}

pub fn capability_package_entry_ref(id: &str) -> Option<&'static CapabilityPackage> {
    capability_catalog()
        .expect("embedded capability catalog must be valid")
        .packages()
        .iter()
        .find(|package| package.id == id)
}

pub fn capability_workflow_owner(workflow_kind: &str) -> Option<&'static str> {
    capability_catalog()
        .expect("embedded capability package catalog must be valid")
        .packages
        .iter()
        .find(|package| {
            package
                .workflow_kinds
                .iter()
                .any(|kind| kind == workflow_kind)
        })
        .map(|package| package.id.as_str())
}

/// Generation checkpoints retain the target kind. Queue-only work retains the task scope.
pub fn capability_workload_owner(
    task_kind: &str,
    task_scope: Option<&str>,
    target_kind: Option<&str>,
) -> Option<&'static str> {
    let owners = &capability_catalog()
        .expect("embedded capability package catalog must be valid")
        .workload_owners;
    [
        target_kind.map(|kind| (None, Some(kind))),
        task_scope.map(|scope| (Some(scope), None)),
        Some((None, None)),
    ]
    .into_iter()
    .flatten()
    .find_map(|(scope, target)| {
        owners
            .iter()
            .find(|owner| {
                owner.task_kind == task_kind
                    && owner.task_scope.as_deref() == scope
                    && owner.target_kind.as_deref() == target
            })
            .map(|owner| owner.package_id.as_str())
    })
}

fn load_catalog() -> Result<CapabilityPackageCatalog, String> {
    let catalog: CapabilityPackageCatalog =
        serde_json::from_str(CAPABILITY_PACKAGE_CATALOG_JSON).map_err(|error| error.to_string())?;
    if catalog.schema_version != CAPABILITY_PACKAGE_CATALOG_SCHEMA_VERSION {
        return Err("capability package catalog schema version is incompatible".into());
    }
    let ids = catalog
        .packages
        .iter()
        .map(|package| package.id.as_str())
        .collect::<HashSet<_>>();
    if ids.len() != catalog.packages.len() || !ids.contains("platform") {
        return Err("capability package ids must be unique and include platform".into());
    }
    let user_packages: HashSet<_> = catalog
        .packages
        .iter()
        .filter(|package| package.kind == CapabilityPackageKind::User)
        .map(|package| package.id.as_str())
        .collect();
    let mut workflow_kinds = HashSet::new();
    for package in &catalog.packages {
        for kind in &package.workflow_kinds {
            if kind.trim().is_empty()
                || package.kind != CapabilityPackageKind::User
                || !workflow_kinds.insert(kind)
            {
                return Err(format!("invalid or duplicate workflow owner: {kind}"));
            }
        }
    }
    let mut workload_keys = HashSet::new();
    for owner in &catalog.workload_owners {
        if owner.task_kind.is_empty()
            || owner.task_scope.as_deref() == Some("")
            || owner.target_kind.as_deref() == Some("")
            || (owner.task_scope.is_some() && owner.target_kind.is_some())
            || !user_packages.contains(owner.package_id.as_str())
            || !workload_keys.insert((
                owner.task_kind.as_str(),
                owner.task_scope.as_deref(),
                owner.target_kind.as_deref(),
            ))
        {
            return Err(format!(
                "invalid or duplicate workload owner: {}",
                owner.task_kind
            ));
        }
    }
    let mut frontend_module_ids = HashSet::new();
    let mut frontend_routes = HashSet::new();
    let mut settings_tabs = HashSet::new();
    for module in &catalog.frontend_modules {
        let Some(owner) = catalog
            .packages
            .iter()
            .find(|package| package.id == module.package_id)
        else {
            return Err(format!("frontend module {} has unknown owner", module.id));
        };
        let valid_source = module.source.starts_with("src/pages/")
            && (module.source.ends_with(".ts") || module.source.ends_with(".tsx"))
            && !module.source.contains(['\\', ':'])
            && !module
                .source
                .split('/')
                .any(|part| matches!(part, "." | ".."));
        if !frontend_module_ids.insert(module.id.as_str())
            || module.id.is_empty()
            || !module
                .id
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
            || module.export_name.is_empty()
            || !module.export_name.bytes().enumerate().all(|(index, byte)| {
                if index == 0 {
                    byte.is_ascii_alphabetic() || byte == b'_' || byte == b'$'
                } else {
                    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$'
                }
            })
            || !valid_source
            || (module.routes.is_empty() && module.settings_tab.is_none())
            || module.settings_tab.as_ref().is_some_and(|tab| {
                !tab.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                    || !tab.bytes().all(|byte| {
                        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'
                    })
                    || !settings_tabs.insert(tab.as_str())
            })
            || module.routes.iter().any(|route| {
                !route.starts_with('/')
                    || route.contains("..")
                    || route.len() >= 256
                    || !frontend_routes.insert(route.as_str())
            })
            || !owner.frontend.contains(&module.id)
        {
            return Err(format!("invalid capability frontend module: {}", module.id));
        }
    }
    for package in &catalog.packages {
        if package.id.is_empty()
            || !package
                .id
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        {
            return Err(format!("invalid capability package id: {}", package.id));
        }
        if package
            .dependencies
            .iter()
            .any(|id| !ids.contains(id.as_str()))
        {
            return Err(format!("{} references an unknown dependency", package.id));
        }
    }
    Ok(catalog)
}
