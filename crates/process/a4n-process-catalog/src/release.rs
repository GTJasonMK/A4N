use std::{
    collections::HashSet,
    ffi::OsStr,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

pub const RELEASE_MANIFEST_SCHEMA_VERSION: u32 = 7;
pub const RELEASE_MANIFEST_ENV: &str = "A4N_RELEASE_MANIFEST_PATH";

pub(crate) fn external_binary_filename(name: &str, windows: bool) -> String {
    if windows {
        format!("{name}.exe")
    } else {
        name.to_owned()
    }
}

pub fn release_manifest_path() -> Result<Option<PathBuf>, String> {
    let executable =
        std::env::current_exe().map_err(|error| format!("读取当前程序路径失败: {error}"))?;
    release_manifest_path_for(
        &executable,
        std::env::var_os(RELEASE_MANIFEST_ENV).as_deref(),
    )
}

pub fn release_manifest_path_for(
    executable: &Path,
    configured: Option<&OsStr>,
) -> Result<Option<PathBuf>, String> {
    if let Some(path) = configured {
        if path.to_string_lossy().trim().is_empty() {
            return Err(format!("{RELEASE_MANIFEST_ENV} 不能为空"));
        }
        return Ok(Some(path.into()));
    }
    let Some(binary_dir) = executable.parent() else {
        return Ok(None);
    };
    let mut candidates = vec![binary_dir.join("release-manifest.json")];
    if let Some(parent) = binary_dir.parent() {
        candidates.push(parent.join("release-manifest.json"));
        if let Some(app_root) = parent.parent() {
            candidates.push(app_root.join("release-manifest.json"));
        }
        candidates.push(parent.join("Resources/release-manifest.json"));
        if parent.file_name() == Some(OsStr::new("Contents")) {
            if let Some(package_root) = parent.parent().and_then(Path::parent) {
                candidates.push(package_root.join("release-manifest.json"));
            }
        }
    }
    Ok(candidates.into_iter().find(|path| path.is_file()))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReleaseManifest {
    pub schema_version: u32,
    pub package: String,
    pub version: String,
    pub target: String,
    pub protocol_version: u32,
    pub capability_packages: Vec<String>,
    #[serde(default)]
    pub frontend: Vec<String>,
    /// 本次发布包含的全部 stateful worker 角色。
    pub workers: Vec<String>,
    /// 本次发布实际携带的 capability service 子集，必须明确列出。
    pub services: Vec<String>,
    /// Shared process runtime and any native libraries loaded by components.
    pub shared_libraries: Vec<String>,
    pub binaries: Vec<ReleaseBinaryManifest>,
    pub tools: Vec<ReleaseToolManifest>,
    pub runtime_files: Vec<ReleaseRuntimeFileManifest>,
}

impl ReleaseManifest {
    pub fn external_binary_filenames(&self) -> Result<HashSet<String>, String> {
        let packages = crate::resolve_capability_package_set(&self.capability_packages)?;
        Ok(packages
            .external_binaries
            .into_iter()
            .map(|name| external_binary_filename(&name, self.target.contains("windows")))
            .collect())
    }

    pub fn selected_package_ids(&self) -> Result<HashSet<String>, String> {
        let workers = self.selected_worker_names()?;
        let services = self.selected_service_names()?;
        let packages = crate::resolve_capability_package_set(&self.capability_packages)?;
        let selected = self
            .capability_packages
            .iter()
            .cloned()
            .collect::<HashSet<_>>();
        if selected.len() != self.capability_packages.len()
            || packages.packages.iter().any(|id| !selected.contains(id))
            || packages.workers.iter().any(|name| !workers.contains(name))
            || packages
                .services
                .iter()
                .any(|name| !services.contains(name))
            || packages
                .frontend
                .iter()
                .any(|name| !self.frontend.contains(name))
            || !self.external_binaries_match(&packages.external_binaries)?
        {
            return Err("release capability packages must declare their complete process dependency closure".into());
        }
        Ok(selected)
    }

    fn external_binaries_match(&self, expected: &[String]) -> Result<bool, String> {
        let windows = self.target.contains("windows");
        let known: HashSet<_> = crate::capability_package_catalog()
            .map_err(|error| error.to_string())?
            .into_iter()
            .flat_map(|package| package.external_binaries)
            .map(|name| external_binary_filename(&name, windows))
            .collect();
        let actual: Vec<_> = self
            .runtime_files
            .iter()
            .filter(|file| known.contains(&file.name))
            .map(|file| file.name.as_str())
            .collect();
        Ok(actual.len() == expected.len()
            && expected
                .iter()
                .all(|name| actual.contains(&external_binary_filename(name, windows).as_str())))
    }

    pub fn selected_worker_names(&self) -> Result<HashSet<String>, String> {
        if self.schema_version != RELEASE_MANIFEST_SCHEMA_VERSION {
            return Err("release manifest schema version is incompatible".into());
        }
        let catalog = crate::stateful_worker_catalog().map_err(|error| error.to_string())?;
        let known = catalog
            .iter()
            .map(|entry| &entry.name)
            .collect::<HashSet<_>>();
        let selected = self.workers.iter().cloned().collect::<HashSet<_>>();
        if selected.len() != self.workers.len() || selected.iter().any(|name| !known.contains(name))
        {
            return Err("release manifest workers must be known and unique".into());
        }
        Ok(selected)
    }

    pub fn selected_service_names(&self) -> Result<HashSet<String>, String> {
        if self.schema_version != RELEASE_MANIFEST_SCHEMA_VERSION {
            return Err("release manifest schema version is incompatible".into());
        }
        let catalog = crate::service_catalog().map_err(|error| error.to_string())?;
        let known = catalog
            .iter()
            .map(|entry| &entry.name)
            .collect::<HashSet<_>>();
        let selected = self.services.iter().cloned().collect::<HashSet<_>>();
        if selected.len() != self.services.len()
            || selected.iter().any(|name| !known.contains(name))
        {
            return Err("release manifest services must be known and unique".into());
        }
        Ok(selected)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReleaseToolCatalogEntry {
    pub package: String,
    pub binary: String,
    #[serde(default)]
    pub http_only: bool,
}

pub fn release_tool_catalog() -> Result<Vec<ReleaseToolCatalogEntry>, serde_json::Error> {
    let mut tools: Vec<_> = serde_json::from_str(include_str!("../release-tools.json"))?;
    let binaries = crate::catalog::embedded_service_catalog()
        .iter()
        .map(|service| &service.binary)
        .chain(
            crate::catalog::embedded_stateful_worker_catalog()
                .iter()
                .map(|worker| &worker.binary),
        );
    tools.extend(binaries.map(|binary| ReleaseToolCatalogEntry {
        package: binary.clone(),
        binary: binary.clone(),
        http_only: false,
    }));
    Ok(tools)
}

pub fn load_release_manifest(path: &Path) -> Result<ReleaseManifest, String> {
    let bytes =
        std::fs::read(path).map_err(|error| format!("读取 release manifest 失败: {error}"))?;
    serde_json::from_slice(&bytes).map_err(|error| format!("解析 release manifest 失败: {error}"))
}

/// Resolve the Worker set once from the installed release manifest.
///
/// Callers use `None` for an unbundled development checkout, where the
/// legacy behavior is to allow every compiled Worker.
pub fn selected_worker_names_from_release_manifest() -> Result<Option<HashSet<String>>, String> {
    let Some(manifest) = load_selected_release_manifest()? else {
        return Ok(None);
    };
    manifest.selected_package_ids()?;
    manifest.selected_worker_names().map(Some)
}

pub fn selected_package_ids_from_release_manifest() -> Result<Option<HashSet<String>>, String> {
    let Some(manifest) = load_selected_release_manifest()? else {
        return Ok(None);
    };
    manifest.selected_package_ids().map(Some)
}

fn load_selected_release_manifest() -> Result<Option<ReleaseManifest>, String> {
    let Some(path) = release_manifest_path()? else {
        return Ok(None);
    };
    load_release_manifest(&path).map(Some)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReleaseBinaryManifest {
    pub name: String,
    pub service: String,
    pub path: String,
    pub version: String,
    pub target: String,
    pub sha256: String,
    pub protocol_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capability_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReleaseRuntimeFileManifest {
    pub name: String,
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReleaseToolManifest {
    pub name: String,
    pub path: String,
    pub version: String,
    pub target: String,
    pub sha256: String,
}
