use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::runtime_libraries::{validate_core_library_requirements, verify_core_libraries};
use crate::{
    CAPABILITY_PACKAGE_PUBLIC_KEY, PackageInstallationEntry, capability_package_entry_ref,
    resolve_capability_package_set,
};

pub const CAPABILITY_INDEX_SCHEMA_VERSION: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CapabilityIndex {
    pub schema_version: u32,
    pub core_version: String,
    pub target: String,
    pub protocol_version: u32,
    pub generated_at: u64,
    pub expires_at: u64,
    pub packages: Vec<CapabilityIndexPackage>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CapabilityIndexPackage {
    pub id: String,
    pub version: String,
    pub archive_url: String,
    pub archive_sha256: String,
    pub archive_signature: String,
    pub manifest_sha256: String,
    pub dependencies: Vec<String>,
    pub required_core_libraries: BTreeMap<String, String>,
}

impl CapabilityIndexPackage {
    pub fn verify_required_core_libraries(&self) -> Result<(), String> {
        verify_core_libraries(&self.required_core_libraries, None)
    }

    pub fn matches_installed(&self, entry: &PackageInstallationEntry) -> bool {
        entry.id == self.id
            && entry.version == self.version
            && (entry.root == crate::installation::BUILTIN_PACKAGE_ROOT
                || entry.manifest_sha256 == self.manifest_sha256)
    }
}

impl CapabilityIndex {
    pub fn installation_order(
        &self,
        package_id: &str,
    ) -> Result<Vec<&CapabilityIndexPackage>, String> {
        self.validate()?;
        let core = resolve_capability_package_set(&[])?.packages;
        let mut visited = HashSet::new();
        let mut ordered = Vec::new();
        fn visit<'a>(
            index: &'a CapabilityIndex,
            id: &str,
            core: &[String],
            visited: &mut HashSet<String>,
            ordered: &mut Vec<&'a CapabilityIndexPackage>,
        ) -> Result<(), String> {
            if !visited.insert(id.into()) || core.iter().any(|entry| entry == id) {
                return Ok(());
            }
            let entry = index
                .packages
                .iter()
                .find(|entry| entry.id == id)
                .ok_or_else(|| format!("capability index is missing package: {id}"))?;
            for dependency in &entry.dependencies {
                visit(index, dependency, core, visited, ordered)?;
            }
            ordered.push(entry);
            Ok(())
        }
        visit(self, package_id, &core, &mut visited, &mut ordered)?;
        Ok(ordered)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != CAPABILITY_INDEX_SCHEMA_VERSION
            || self.core_version.trim().is_empty()
            || self.target.trim().is_empty()
            || self.packages.is_empty()
            || self.protocol_version == 0
            || self.generated_at >= self.expires_at
        {
            return Err("capability index header is invalid".into());
        }
        let mut ids = HashSet::new();
        for package in &self.packages {
            validate_core_library_requirements(&package.required_core_libraries)?;
            if !ids.insert(package.id.as_str())
                || capability_package_entry_ref(&package.id).is_none()
                || package.version.trim().is_empty()
                || package.archive_url.trim().is_empty()
                || !valid_sha256(&package.archive_sha256)
                || !valid_sha256(&package.manifest_sha256)
                || package.archive_signature.trim().is_empty()
            {
                return Err(format!(
                    "capability index package is invalid: {}",
                    package.id
                ));
            }
            let declared = capability_package_entry_ref(&package.id)
                .expect("package existence checked above")
                .dependencies
                .iter()
                .collect::<HashSet<_>>();
            let actual = package.dependencies.iter().collect::<HashSet<_>>();
            if declared != actual || actual.len() != package.dependencies.len() {
                return Err(format!(
                    "capability index dependencies do not match catalog: {}",
                    package.id
                ));
            }
        }
        let requested: Vec<String> = self
            .packages
            .iter()
            .map(|package| package.id.clone())
            .collect();
        let closure = resolve_capability_package_set(&requested)?.packages;
        let core = resolve_capability_package_set(&[])?.packages;
        if closure
            .iter()
            .any(|id| !ids.contains(id.as_str()) && !core.contains(id))
        {
            return Err("capability index is missing dependency closure".into());
        }
        Ok(())
    }

    pub fn validate_for_host(
        &self,
        core_version: &str,
        target: &str,
        protocol_version: u32,
        now: u64,
    ) -> Result<(), String> {
        self.validate()?;
        if self.core_version != core_version
            || self.target != target
            || self.protocol_version != protocol_version
        {
            return Err(
                "capability index is incompatible with this Host version, target or protocol"
                    .into(),
            );
        }
        if self.generated_at > now || self.expires_at <= now {
            return Err("capability index is expired or not yet valid".into());
        }
        Ok(())
    }
}

pub fn verify_signed_capability_index(
    bytes: &[u8],
    signature: &str,
) -> Result<CapabilityIndex, String> {
    verify_capability_signature(bytes, signature)?;
    let index: CapabilityIndex = serde_json::from_slice(bytes)
        .map_err(|error| format!("解析 capability index 失败: {error}"))?;
    index.validate()?;
    Ok(index)
}

pub fn verify_capability_signature(bytes: &[u8], signature: &str) -> Result<(), String> {
    verify_signature_with_key(bytes, signature, CAPABILITY_PACKAGE_PUBLIC_KEY)
}

pub(crate) fn verify_signature_with_key(
    bytes: &[u8],
    signature: &str,
    public_key: &str,
) -> Result<(), String> {
    let public_key = minisign_verify::PublicKey::decode(public_key)
        .map_err(|error| format!("解析 capability index 公钥失败: {error}"))?;
    let signature = minisign_verify::Signature::decode(signature)
        .map_err(|error| format!("解析 capability index 签名失败: {error}"))?;
    public_key
        .verify(bytes, &signature, false)
        .map_err(|error| format!("capability 签名校验失败: {error}"))
}

pub fn verify_capability_archive_signature(
    mut archive: impl std::io::Read,
    signature: &str,
) -> Result<(), String> {
    let public_key = minisign_verify::PublicKey::decode(CAPABILITY_PACKAGE_PUBLIC_KEY)
        .map_err(|error| format!("解析 capability 公钥失败: {error}"))?;
    let signature = minisign_verify::Signature::decode(signature)
        .map_err(|error| format!("解析 capability 签名失败: {error}"))?;
    let mut verifier = public_key
        .verify_stream(&signature)
        .map_err(|error| format!("capability archive 必须使用 Minisign 预哈希签名: {error}"))?;
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = archive
            .read(&mut buffer)
            .map_err(|error| format!("读取 capability archive 失败: {error}"))?;
        if count == 0 {
            break;
        }
        verifier.update(&buffer[..count]);
    }
    verifier
        .finalize()
        .map_err(|error| format!("capability archive 签名校验失败: {error}"))
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_rejects_missing_dependency_closure() {
        let index = CapabilityIndex {
            schema_version: CAPABILITY_INDEX_SCHEMA_VERSION,
            core_version: "1.0.0".into(),
            target: "linux-x86_64".into(),
            protocol_version: 1,
            generated_at: 100,
            expires_at: 200,
            packages: vec![CapabilityIndexPackage {
                id: "video".into(),
                version: "1.0.0".into(),
                archive_url: "https://example.invalid/video.zip".into(),
                archive_sha256: "a".repeat(64),
                manifest_sha256: "b".repeat(64),
                archive_signature: "signature".into(),
                dependencies: vec![],
                required_core_libraries: BTreeMap::new(),
            }],
        };
        assert!(index.validate().is_err());
    }

    fn valid_index() -> CapabilityIndex {
        let packages = resolve_capability_package_set(&["video".into()])
            .unwrap()
            .packages;
        CapabilityIndex {
            schema_version: CAPABILITY_INDEX_SCHEMA_VERSION,
            core_version: "1.0.0".into(),
            target: "x86_64-unknown-linux-gnu".into(),
            protocol_version: 1,
            generated_at: 100,
            expires_at: 200,
            packages: packages
                .into_iter()
                .map(|id| CapabilityIndexPackage {
                    dependencies: capability_package_entry_ref(&id)
                        .unwrap()
                        .dependencies
                        .clone(),
                    archive_url: format!("https://example.invalid/{id}.zip"),
                    id,
                    version: "1.0.0".into(),
                    archive_sha256: "a".repeat(64),
                    manifest_sha256: "b".repeat(64),
                    archive_signature: "signature".into(),
                    required_core_libraries: BTreeMap::new(),
                })
                .collect(),
        }
    }

    #[test]
    fn index_requires_matching_host_and_valid_time_window() {
        let index = valid_index();
        assert!(
            index
                .validate_for_host("1.0.0", &index.target, 1, 100)
                .is_ok()
        );
        for (version, target, protocol, now) in [
            ("2.0.0", index.target.as_str(), 1, 150),
            ("1.0.0", "aarch64-apple-darwin", 1, 150),
            ("1.0.0", index.target.as_str(), 2, 150),
            ("1.0.0", index.target.as_str(), 1, 99),
            ("1.0.0", index.target.as_str(), 1, 200),
        ] {
            assert!(
                index
                    .validate_for_host(version, target, protocol, now)
                    .is_err()
            );
        }
    }

    #[test]
    fn only_the_same_signed_manifest_or_the_prebundled_package_can_be_reused() {
        let index = valid_index();
        let package = &index.packages[0];
        let mut installed = PackageInstallationEntry {
            id: package.id.clone(),
            version: package.version.clone(),
            root: "bundles/optional".into(),
            manifest_sha256: "f".repeat(64),
        };
        assert!(!package.matches_installed(&installed));
        installed.manifest_sha256 = package.manifest_sha256.clone();
        assert!(package.matches_installed(&installed));
        installed.root = crate::installation::BUILTIN_PACKAGE_ROOT.into();
        installed.manifest_sha256 = "f".repeat(64);
        assert!(package.matches_installed(&installed));
    }

    #[test]
    fn index_rejects_duplicate_dependencies_and_missing_provider() {
        let mut index = valid_index();
        index
            .packages
            .retain(|package| package.id != "video-provider");
        assert!(index.validate().is_err());
        let mut index = valid_index();
        let video = index
            .packages
            .iter_mut()
            .find(|package| package.id == "video")
            .unwrap();
        video.dependencies.push(video.dependencies[0].clone());
        assert!(index.validate().is_err());
    }

    #[test]
    fn index_and_archive_reject_unsigned_payloads() {
        assert!(verify_signed_capability_index(b"{}", "unsigned").is_err());
        assert!(verify_capability_archive_signature(&b"archive"[..], "unsigned").is_err());
    }

    #[test]
    fn installation_order_reuses_core_and_installs_shared_providers_before_consumers() {
        let mut index = valid_index();
        let core = resolve_capability_package_set(&[]).unwrap().packages;
        index.packages.retain(|entry| !core.contains(&entry.id));
        let ordered = index.installation_order("video").unwrap();
        assert_eq!(ordered.last().unwrap().id, "video");
        let ids = ordered
            .iter()
            .map(|entry| entry.id.as_str())
            .collect::<HashSet<_>>();
        assert!(!ids.contains("platform"));
        assert!(ids.contains("video-provider"));
        assert!(ids.contains("media-runtime"));
        assert_eq!(ids.len(), ordered.len());
        for (position, entry) in ordered.iter().enumerate() {
            for dependency in &entry.dependencies {
                assert!(
                    core.contains(dependency)
                        || ordered[..position]
                            .iter()
                            .any(|entry| &entry.id == dependency)
                );
            }
        }
    }
}
