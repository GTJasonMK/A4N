use std::collections::HashSet;

use serde::{Deserialize, Serialize};

pub const RELEASE_MANIFEST_SCHEMA_VERSION: u32 = 6;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReleaseManifest {
    pub schema_version: u32,
    pub package: String,
    pub version: String,
    pub target: String,
    pub protocol_version: u32,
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
        if selected.is_empty()
            || selected.len() != self.services.len()
            || selected.iter().any(|name| !known.contains(name))
        {
            return Err("release manifest services must be non-empty, known and unique".into());
        }
        Ok(selected)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReleaseToolCatalogEntry {
    pub package: String,
    pub binary: String,
}

pub fn release_tool_catalog() -> Result<Vec<ReleaseToolCatalogEntry>, serde_json::Error> {
    serde_json::from_str(include_str!("../release-tools.json"))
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
