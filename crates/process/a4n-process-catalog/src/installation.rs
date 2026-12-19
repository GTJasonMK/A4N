use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::runtime_libraries::{
    core_library_name, validate_core_library_requirements, verify_core_libraries,
};
use crate::{
    CapabilityPackageKind, capability_package_entry_ref, catalog::embedded_stateful_worker_catalog,
    resolve_capability_package_set, stateful_worker_catalog_entry_ref,
};

pub const PACKAGE_INSTALLATION_LOCK_SCHEMA_VERSION: u32 = 1;
pub const PACKAGE_INSTALLATION_LOCK_FILE: &str = "installed-packages.json";
pub const PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION: u32 = 2;
pub const PACKAGE_BUNDLE_MANIFEST_FILE: &str = "package-manifest.json";
pub const PACKAGE_BUNDLE_SIGNATURE_FILE: &str = "package-manifest.json.sig";
pub const BUILTIN_PACKAGE_ROOT: &str = "builtin";
const PACKAGE_ROLLBACK_LOCK_FILE: &str = ".package-rollback.json";
pub const CAPABILITY_PACKAGE_PUBLIC_KEY: &str = include_str!("../capability-package.pub");

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PackageInstallationLock {
    pub schema_version: u32,
    pub packages: Vec<PackageInstallationEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PackageInstallationEntry {
    pub id: String,
    pub version: String,
    pub root: String,
    pub manifest_sha256: String,
}

impl PackageInstallationEntry {
    pub fn artifact_identity(&self) -> (&str, &str) {
        (&self.version, &self.manifest_sha256)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PackageBundleManifest {
    pub schema_version: u32,
    pub package_ids: Vec<String>,
    pub version: String,
    pub required_core_libraries: BTreeMap<String, String>,
    pub files: Vec<PackageBundleFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PackageBundleFile {
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub struct PackageStore {
    pub(crate) root: PathBuf,
}

impl PackageStore {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            root: data_dir.into().join("packages"),
        }
    }

    pub fn lock_path(&self) -> PathBuf {
        self.root.join(PACKAGE_INSTALLATION_LOCK_FILE)
    }

    pub fn load_lock(&self) -> Result<Option<PackageInstallationLock>, String> {
        Ok(self.recover()?.map(|(_, lock)| lock))
    }

    pub fn recover(&self) -> Result<Option<(bool, PackageInstallationLock)>, String> {
        let _guard = self.acquire_lock()?;
        self.recover_locked()
    }

    pub(crate) fn acquire_lock(&self) -> Result<fs::File, String> {
        fs::create_dir_all(&self.root)
            .map_err(|error| format!("创建 package store 失败: {error}"))?;
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.root.join(".store.lock"))
            .map_err(|error| format!("打开 package store 锁失败: {error}"))?;
        file.lock()
            .map_err(|error| format!("锁定 package store 失败: {error}"))?;
        Ok(file)
    }

    pub(crate) fn installed_bundle_manifest(
        &self,
        entry: &PackageInstallationEntry,
        signed: bool,
    ) -> Result<PackageBundleManifest, String> {
        let root = self.root.join(&entry.root);
        let bytes = fs::read(root.join(PACKAGE_BUNDLE_MANIFEST_FILE))
            .map_err(|error| format!("读取已安装 package manifest 失败: {error}"))?;
        if sha256_bytes(&bytes) != entry.manifest_sha256 {
            return Err("已安装 package manifest 哈希不匹配".into());
        }
        verify_bundle_signature(&root, &bytes, signed)?;
        let manifest: PackageBundleManifest = serde_json::from_slice(&bytes)
            .map_err(|error| format!("解析已安装 package manifest 失败: {error}"))?;
        validate_bundle_manifest(&manifest)?;
        if manifest.version != entry.version || !manifest.package_ids.contains(&entry.id) {
            return Err("已安装 package manifest 与安装锁不一致".into());
        }
        Ok(manifest)
    }

    pub(crate) fn recover_locked(&self) -> Result<Option<(bool, PackageInstallationLock)>, String> {
        let builtins = builtin_installation_lock(false)?;
        self.recover_with_builtins_locked(builtins.as_ref())
    }

    fn recover_with_builtins_locked(
        &self,
        builtins: Option<&PackageInstallationLock>,
    ) -> Result<Option<(bool, PackageInstallationLock)>, String> {
        self.cleanup_staging()?;
        let path = self.lock_path();
        let read = |path: &Path| -> Result<_, String> {
            let Some((mut migrated, mut lock)) = load_compatible_installation_lock(self, path)?
            else {
                return Ok(None);
            };
            if let Some(builtins) = builtins {
                migrated |= reconcile_builtin_entries(&mut lock, builtins)?;
            }
            Ok(Some((migrated, lock)))
        };
        match read(&path) {
            Ok(Some((migrated, lock))) => {
                if migrated {
                    write_package_installation_lock_atomic(&path, &lock)?;
                }
                Ok(Some((migrated, lock)))
            }
            Ok(None) => {
                let backup = package_installation_lock_backup_path(&path);
                let Some((_, lock)) = read(&backup)? else {
                    return Ok(builtins.cloned().map(|lock| (false, lock)));
                };
                write_package_installation_lock_without_backup(&path, &lock)?;
                Ok(Some((true, lock)))
            }
            Err(primary_error) => {
                let backup = package_installation_lock_backup_path(&path);
                let Some((_, lock)) = read(&backup)? else {
                    return Err(primary_error);
                };
                write_package_installation_lock_without_backup(&path, &lock)?;
                Ok(Some((true, lock)))
            }
        }
    }

    fn cleanup_staging(&self) -> Result<(), String> {
        let staging = self.root.join(".staging");
        if !staging.is_dir() {
            return Ok(());
        }
        for entry in fs::read_dir(&staging)
            .map_err(|error| format!("读取 package staging 目录失败: {error}"))?
        {
            let entry = entry.map_err(|error| format!("读取 package staging 项失败: {error}"))?;
            let path = entry.path();
            if path.is_dir() {
                fs::remove_dir_all(&path)
                    .map_err(|error| format!("清理 package staging 失败: {error}"))?;
            } else {
                fs::remove_file(&path)
                    .map_err(|error| format!("清理 package staging 文件失败: {error}"))?;
            }
        }
        Ok(())
    }

    pub fn install_bundle(&self, source: &Path) -> Result<PackageInstallationLock, String> {
        self.install_bundle_with_signature_policy(source, None)
    }

    pub fn install_signed_bundle(
        &self,
        source: &Path,
        expected_manifest_sha256: &str,
    ) -> Result<PackageInstallationLock, String> {
        self.install_bundle_with_signature_policy(source, Some(expected_manifest_sha256))
    }

    fn install_bundle_with_signature_policy(
        &self,
        source: &Path,
        expected_signed_manifest_sha256: Option<&str>,
    ) -> Result<PackageInstallationLock, String> {
        let _guard = self.acquire_lock()?;
        let manifest_path = source.join(PACKAGE_BUNDLE_MANIFEST_FILE);
        let manifest_bytes = fs::read(&manifest_path)
            .map_err(|error| format!("读取 package bundle manifest 失败: {error}"))?;
        let manifest_sha256 = sha256_bytes(&manifest_bytes);
        if expected_signed_manifest_sha256.is_some_and(|expected| expected != manifest_sha256) {
            return Err("安装来源的清单哈希与文件操作目标不一致".into());
        }
        let require_signature = expected_signed_manifest_sha256.is_some();
        verify_bundle_signature(source, &manifest_bytes, require_signature)?;
        let manifest: PackageBundleManifest = serde_json::from_slice(&manifest_bytes)
            .map_err(|error| format!("解析 package bundle manifest 失败: {error}"))?;
        validate_bundle_manifest(&manifest)?;
        if require_signature {
            validate_bundle_worker_ownership(&manifest)?;
        }
        verify_core_libraries(&manifest.required_core_libraries, None)?;
        validate_bundle_source_files(source, &manifest)?;
        let actual = manifest.package_ids.iter().cloned().collect::<HashSet<_>>();
        let existing = match self.recover_locked()?.map(|(_, lock)| lock) {
            Some(lock) => Some(lock),
            None => builtin_installation_lock(require_signature)?,
        };
        let installed_ids = existing
            .as_ref()
            .map(|lock| lock.package_ids())
            .unwrap_or_default();
        let requested = actual
            .iter()
            .cloned()
            .chain(installed_ids.iter().cloned())
            .collect::<Vec<_>>();
        let required = resolve_capability_package_set(&requested)?.packages;
        if required
            .iter()
            .any(|id| !actual.contains(id) && !installed_ids.contains(id))
        {
            return Err("package bundle dependencies are not installed".into());
        }
        if let Some(lock) = existing.as_ref()
            && actual.iter().all(|package_id| {
                lock.packages.iter().any(|package| {
                    &package.id == package_id
                        && package.version == manifest.version
                        && package.manifest_sha256 == manifest_sha256
                })
            })
        {
            return Ok(lock.clone());
        }

        let base_bundle_root = format!("bundles/{}", manifest.version);
        let mut bundle_root = base_bundle_root.clone();
        let mut destination = self.root.join(&bundle_root);
        if destination.exists() {
            let artifact_root = format!("{base_bundle_root}-{}", &manifest_sha256[..16]);
            bundle_root = artifact_root.clone();
            destination = self.root.join(&bundle_root);
            let mut sequence = 1;
            while destination.exists() {
                bundle_root = format!("{artifact_root}-{sequence}");
                destination = self.root.join(&bundle_root);
                sequence += 1;
            }
        }
        let staging =
            self.root
                .join(".staging")
                .join(format!("{}-{}", manifest.version, std::process::id()));
        if staging.exists() {
            fs::remove_dir_all(&staging)
                .map_err(|error| format!("清理旧 package staging 失败: {error}"))?;
        }
        fs::create_dir_all(&staging)
            .map_err(|error| format!("创建 package staging 失败: {error}"))?;
        if let Err(error) = copy_bundle_files(source, &staging, &manifest.files) {
            let _ = fs::remove_dir_all(&staging);
            return Err(error);
        }
        fs::write(staging.join(PACKAGE_BUNDLE_MANIFEST_FILE), &manifest_bytes)
            .map_err(|error| format!("写入 package bundle manifest 失败: {error}"))?;
        if source.join(PACKAGE_BUNDLE_SIGNATURE_FILE).is_file() {
            fs::copy(
                source.join(PACKAGE_BUNDLE_SIGNATURE_FILE),
                staging.join(PACKAGE_BUNDLE_SIGNATURE_FILE),
            )
            .map_err(|error| format!("保存 package bundle 签名失败: {error}"))?;
        }
        if let Some(previous) = &existing {
            fs::write(
                staging.join(PACKAGE_ROLLBACK_LOCK_FILE),
                serde_json::to_vec(previous)
                    .map_err(|error| format!("序列化 package 回滚快照失败: {error}"))?,
            )
            .map_err(|error| format!("保存 package 回滚快照失败: {error}"))?;
        }
        fs::create_dir_all(destination.parent().expect("bundle destination has parent"))
            .map_err(|error| format!("创建 package bundle 目录失败: {error}"))?;
        fs::rename(&staging, &destination)
            .map_err(|error| format!("原子切换 package bundle 失败: {error}"))?;

        let mut lock = existing.unwrap_or(PackageInstallationLock {
            schema_version: PACKAGE_INSTALLATION_LOCK_SCHEMA_VERSION,
            packages: Vec::new(),
        });
        lock.packages
            .retain(|package| !actual.contains(&package.id));
        lock.packages
            .extend(actual.iter().cloned().map(|id| PackageInstallationEntry {
                id,
                version: manifest.version.clone(),
                root: bundle_root.clone(),
                manifest_sha256: manifest_sha256.clone(),
            }));
        if let Err(error) = write_package_installation_lock_atomic(&self.lock_path(), &lock) {
            return Err(error);
        }
        Ok(lock)
    }

    pub fn remove_package(&self, package_id: &str) -> Result<PackageInstallationLock, String> {
        let _guard = self.acquire_lock()?;
        let builtins = builtin_installation_lock(false)?;
        let mut lock = self
            .recover_with_builtins_locked(builtins.as_ref())?
            .map(|(_, lock)| lock)
            .ok_or_else(|| "package installation lock is missing".to_string())?;
        let entry = lock
            .packages
            .iter()
            .find(|package| package.id == package_id)
            .ok_or_else(|| format!("package is not installed: {package_id}"))?;
        let definition = capability_package_entry_ref(package_id)
            .ok_or_else(|| format!("unknown package: {package_id}"))?;
        if definition.required {
            return Err(format!("required package cannot be removed: {package_id}"));
        }
        if entry.root == BUILTIN_PACKAGE_ROOT
            || builtins
                .as_ref()
                .is_some_and(|lock| lock.packages.iter().any(|entry| entry.id == package_id))
        {
            return Err(format!(
                "功能包 {package_id} 由当前 Core 交付，可停用或回滚选装版本"
            ));
        }
        let dependents = lock
            .packages
            .iter()
            .filter(|package| package.id != package_id)
            .filter_map(|package| capability_package_entry_ref(&package.id))
            .filter(|package| {
                package
                    .dependencies
                    .iter()
                    .any(|dependency| dependency == package_id)
            })
            .map(|package| package.id.clone())
            .collect::<Vec<_>>();
        if !dependents.is_empty() {
            return Err(format!(
                "package {package_id} is required by {}",
                dependents.join(", ")
            ));
        }
        let released = resolve_capability_package_set(&[package_id.to_owned()])?.packages;
        let requested = lock
            .packages
            .iter()
            .filter(|entry| {
                entry.id != package_id
                    && (entry.root == BUILTIN_PACKAGE_ROOT
                        || !released.contains(&entry.id)
                        || capability_package_entry_ref(&entry.id)
                            .is_some_and(|package| package.kind == CapabilityPackageKind::User))
            })
            .map(|entry| entry.id.clone())
            .collect::<Vec<_>>();
        let retained = resolve_capability_package_set(&requested)?.packages;
        let previous_roots = self.rollback_referenced_roots(&lock)?;
        lock.packages.retain(|entry| retained.contains(&entry.id));
        self.retire_bundles(&lock, previous_roots)?;
        Ok(lock)
    }

    pub fn rollback_last_install(
        &self,
        package_id: &str,
        expected_artifact: Option<(&str, &str)>,
    ) -> Result<PackageInstallationLock, String> {
        let _guard = self.acquire_lock()?;
        let builtins = builtin_installation_lock(false)?;
        let current = self
            .recover_with_builtins_locked(builtins.as_ref())?
            .map(|(_, lock)| lock)
            .ok_or_else(|| "package installation lock is missing".to_string())?;
        let current_entry = current
            .packages
            .iter()
            .find(|package| package.id == package_id)
            .ok_or_else(|| format!("package is not installed: {package_id}"))?;
        let previous = self.rollback_snapshot(current_entry)?;
        let target = rollback_entry(&previous, builtins.as_ref(), package_id)?;
        if target.map(PackageInstallationEntry::artifact_identity) != expected_artifact {
            return Err("已安装包的回滚目标与操作记录不一致".into());
        }
        let affected = current
            .packages
            .iter()
            .filter(|entry| entry.root == current_entry.root)
            .map(|entry| entry.id.as_str())
            .collect::<HashSet<_>>();
        let mut restored = current.clone();
        restored
            .packages
            .retain(|entry| !affected.contains(entry.id.as_str()));
        for package in current
            .packages
            .iter()
            .filter(|entry| affected.contains(entry.id.as_str()))
        {
            let Some(entry) = rollback_entry(&previous, builtins.as_ref(), &package.id)? else {
                continue;
            };
            if entry.root != BUILTIN_PACKAGE_ROOT {
                let manifest = self.installed_bundle_manifest(entry, false)?;
                verify_core_libraries(&manifest.required_core_libraries, None)?;
            }
            restored.packages.push(entry.clone());
        }
        self.retire_bundles(&restored, self.rollback_referenced_roots(&current)?)?;
        Ok(restored)
    }

    pub fn rollback_target(
        &self,
        package_id: &str,
    ) -> Result<Option<PackageInstallationEntry>, String> {
        let _guard = self.acquire_lock()?;
        let builtins = builtin_installation_lock(false)?;
        let current = self
            .recover_with_builtins_locked(builtins.as_ref())?
            .map(|(_, lock)| lock)
            .ok_or_else(|| "package installation lock is missing".to_string())?;
        let entry = current
            .packages
            .iter()
            .find(|entry| entry.id == package_id)
            .ok_or_else(|| format!("package is not installed: {package_id}"))?;
        let previous = self.rollback_snapshot(entry)?;
        rollback_entry(&previous, builtins.as_ref(), package_id).map(|entry| entry.cloned())
    }

    fn rollback_snapshot(
        &self,
        entry: &PackageInstallationEntry,
    ) -> Result<PackageInstallationLock, String> {
        load_compatible_installation_lock(
            self,
            &self.root.join(&entry.root).join(PACKAGE_ROLLBACK_LOCK_FILE),
        )?
        .map(|(_, lock)| lock)
        .ok_or_else(|| format!("package has no rollback version: {}", entry.id))
    }

    fn rollback_referenced_roots(
        &self,
        lock: &PackageInstallationLock,
    ) -> Result<HashSet<String>, String> {
        let mut roots = HashSet::new();
        let mut visited = HashSet::new();
        let mut pending = lock
            .packages
            .iter()
            .map(|entry| (entry.id.clone(), entry.root.clone()))
            .collect::<Vec<_>>();
        while let Some((id, root)) = pending.pop() {
            if !visited.insert((id.clone(), root.clone())) {
                continue;
            }
            roots.insert(root.clone());
            if root == BUILTIN_PACKAGE_ROOT {
                continue;
            }
            if let Some((_, previous)) = load_compatible_installation_lock(
                self,
                &self.root.join(&root).join(PACKAGE_ROLLBACK_LOCK_FILE),
            )? && let Some(entry) = previous.packages.into_iter().find(|entry| entry.id == id)
            {
                pending.push((id, entry.root));
            }
        }
        Ok(roots)
    }

    fn retire_bundles(
        &self,
        lock: &PackageInstallationLock,
        previous_roots: HashSet<String>,
    ) -> Result<(), String> {
        let retained_roots = self.rollback_referenced_roots(lock)?;
        let path = self.lock_path();
        write_package_installation_lock_without_backup(&path, lock)?;
        // Recovery must not restore entries whose files are about to be reclaimed.
        write_package_installation_lock_without_backup(
            &package_installation_lock_backup_path(&path),
            lock,
        )?;
        for root in previous_roots.difference(&retained_roots).filter(|root| {
            root.strip_prefix("bundles/")
                .is_some_and(|name| !name.contains('/'))
        }) {
            let path = self.root.join(root);
            if path.is_dir() {
                fs::remove_dir_all(path)
                    .map_err(|error| format!("删除 package bundle 失败: {error}"))?;
            }
        }
        Ok(())
    }
}

pub(crate) fn verify_bundle_signature(
    source: &Path,
    manifest_bytes: &[u8],
    require_signature: bool,
) -> Result<(), String> {
    let signature_path = source.join(PACKAGE_BUNDLE_SIGNATURE_FILE);
    let signature = match fs::read_to_string(&signature_path) {
        Ok(signature) => signature,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && !require_signature => {
            return Ok(());
        }
        Err(error) => return Err(format!("读取 package bundle 签名失败: {error}")),
    };
    crate::verify_capability_signature(manifest_bytes, &signature)
}

impl PackageInstallationLock {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != PACKAGE_INSTALLATION_LOCK_SCHEMA_VERSION {
            return Err("package installation lock schema version is incompatible".into());
        }
        let mut ids = HashSet::new();
        for package in &self.packages {
            if !ids.insert(package.id.as_str()) {
                return Err(format!(
                    "package installation lock contains duplicate package: {}",
                    package.id
                ));
            }
            if crate::capability_package_entry_ref(&package.id).is_none() {
                return Err(format!(
                    "package installation lock contains unknown package: {}",
                    package.id
                ));
            }
            if package.version.trim().is_empty()
                || package.root.trim().is_empty()
                || !valid_sha256(&package.manifest_sha256)
                || !valid_relative_path(&package.root)
            {
                return Err(format!(
                    "package installation lock entry is invalid: {}",
                    package.id
                ));
            }
        }
        let requested = self
            .packages
            .iter()
            .map(|package| package.id.clone())
            .collect::<Vec<_>>();
        let resolved = crate::resolve_capability_package_set(&requested)?
            .packages
            .into_iter()
            .collect::<HashSet<_>>();
        if resolved.len() != ids.len() || resolved.iter().any(|id| !ids.contains(id.as_str())) {
            return Err("package installation lock is missing dependency closure".into());
        }
        Ok(())
    }

    pub fn package_ids(&self) -> HashSet<String> {
        self.packages
            .iter()
            .map(|package| package.id.clone())
            .collect()
    }
}

pub fn load_package_installation_lock(
    path: &Path,
) -> Result<Option<PackageInstallationLock>, String> {
    let lock = decode_installation_lock(path)?;
    if let Some(lock) = &lock {
        lock.validate()?;
    }
    Ok(lock)
}

fn decode_installation_lock(path: &Path) -> Result<Option<PackageInstallationLock>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    let bytes =
        fs::read(path).map_err(|error| format!("读取 package installation lock 失败: {error}"))?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|error| format!("解析 package installation lock 失败: {error}"))
}

fn load_compatible_installation_lock(
    store: &PackageStore,
    path: &Path,
) -> Result<Option<(bool, PackageInstallationLock)>, String> {
    let Some(mut lock) = decode_installation_lock(path)? else {
        return Ok(None);
    };
    let migrated = retire_incompatible_packages(store, &mut lock);
    lock.validate()?;
    Ok(Some((migrated, lock)))
}

fn reconcile_builtin_entries(
    lock: &mut PackageInstallationLock,
    builtins: &PackageInstallationLock,
) -> Result<bool, String> {
    let mut replacements = builtins
        .packages
        .iter()
        .map(|entry| (entry.id.as_str(), entry))
        .collect::<BTreeMap<_, _>>();
    let mut changed = false;
    let mut retired = HashSet::new();
    lock.packages.retain_mut(|entry| {
        let replacement = replacements.remove(entry.id.as_str());
        let required =
            capability_package_entry_ref(&entry.id).is_some_and(|package| package.required);
        if entry.root != BUILTIN_PACKAGE_ROOT && !required {
            return true;
        }
        if let Some(replacement) = replacement {
            if *entry != *replacement {
                *entry = replacement.clone();
                changed = true;
            }
            return true;
        }
        retired.insert(entry.id.clone());
        changed = true;
        false
    });
    changed |= !replacements.is_empty();
    lock.packages.extend(replacements.into_values().cloned());
    changed |= retire_dependent_entries(lock, retired);
    lock.validate()?;
    Ok(changed)
}

fn rollback_entry<'a>(
    previous: &'a PackageInstallationLock,
    builtins: Option<&'a PackageInstallationLock>,
    package_id: &str,
) -> Result<Option<&'a PackageInstallationEntry>, String> {
    let target = previous
        .packages
        .iter()
        .find(|entry| entry.id == package_id);
    let Some(builtins) = builtins else {
        return Ok(target);
    };
    if target.is_some_and(|entry| entry.root != BUILTIN_PACKAGE_ROOT) {
        return Ok(target);
    }
    let current = builtins
        .packages
        .iter()
        .find(|entry| entry.id == package_id);
    if target.is_some() && current.is_none() {
        return Err(format!("当前 Core 未交付回滚目标功能包 {package_id}"));
    }
    Ok(current)
}

fn retire_incompatible_packages(store: &PackageStore, lock: &mut PackageInstallationLock) -> bool {
    let legacy_owner = |id: &str| matches!(id, "vector-provider" | "embedding-provider");
    let legacy_roots = lock
        .packages
        .iter()
        .filter(|entry| legacy_owner(&entry.id))
        .map(|entry| entry.root.clone())
        .collect::<HashSet<_>>();
    // The old signature binds the combined owner. Keep its files and invalidate
    // every lock entry whose artifact or dependency still refers to that owner.
    let mut invalidated = lock
        .packages
        .iter()
        .filter(|entry| {
            legacy_owner(&entry.id)
                || (entry.root != BUILTIN_PACKAGE_ROOT && legacy_roots.contains(&entry.root))
        })
        .map(|entry| entry.id.clone())
        .collect::<HashSet<_>>();
    if !legacy_roots.is_empty() && !lock.packages.iter().any(|entry| entry.id == "rag-provider") {
        invalidated.insert("rag-provider".to_owned());
    }
    // Older media and lineage bundles lack the separately signed snapshot reader.
    if !lock
        .packages
        .iter()
        .any(|entry| entry.id == "source-snapshot-reader")
    {
        invalidated.insert("source-snapshot-reader".to_owned());
    }
    // An old bundle may predate its package's Worker. Leave its files for recovery.
    for entry in &lock.packages {
        if entry.root == BUILTIN_PACKAGE_ROOT || !valid_relative_path(&entry.root) {
            continue;
        }
        let Some(package) = capability_package_entry_ref(&entry.id) else {
            continue;
        };
        if package.required || package.workers.is_empty() {
            continue;
        }
        if let Ok(manifest) = store.installed_bundle_manifest(entry, false)
            && manifest.package_ids.len() == 1
            && package.workers.iter().any(|name| {
                stateful_worker_catalog_entry_ref(name)
                    .is_some_and(|worker| !bundle_has_worker(&manifest, &worker.binary))
            })
        {
            invalidated.insert(entry.id.clone());
        }
    }
    retire_dependent_entries(lock, invalidated)
}

fn retire_dependent_entries(
    lock: &mut PackageInstallationLock,
    mut invalidated: HashSet<String>,
) -> bool {
    loop {
        let count = invalidated.len();
        for entry in &lock.packages {
            if capability_package_entry_ref(&entry.id).is_some_and(|definition| {
                definition
                    .dependencies
                    .iter()
                    .any(|id| invalidated.contains(id))
            }) {
                invalidated.insert(entry.id.clone());
            }
        }
        if invalidated.len() == count {
            break;
        }
    }
    let count = lock.packages.len();
    lock.packages
        .retain(|entry| !invalidated.contains(&entry.id));
    lock.packages.len() != count
}

fn bundle_has_worker(manifest: &PackageBundleManifest, binary: &str) -> bool {
    let path = worker_bundle_path(binary);
    manifest.files.iter().any(|file| file.path == path)
}

fn worker_bundle_path(binary: &str) -> String {
    let extension = if cfg!(windows) { ".exe" } else { "" };
    format!("bin/{binary}{extension}")
}

fn validate_bundle_worker_ownership(manifest: &PackageBundleManifest) -> Result<(), String> {
    let owned = manifest
        .package_ids
        .iter()
        .filter_map(|id| capability_package_entry_ref(id))
        .flat_map(|package| &package.workers)
        .collect::<HashSet<_>>();
    for worker in embedded_stateful_worker_catalog() {
        if owned.contains(&worker.name) != bundle_has_worker(manifest, &worker.binary) {
            return Err(format!(
                "Worker {} 归属与签名归档不匹配，请安装与当前 Core 配套的功能包",
                worker.name
            ));
        }
    }
    Ok(())
}

pub fn write_package_installation_lock_atomic(
    path: &Path,
    lock: &PackageInstallationLock,
) -> Result<(), String> {
    lock.validate()?;
    let parent = path
        .parent()
        .ok_or_else(|| "package installation lock path has no parent".to_string())?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("创建 package installation lock 目录失败: {error}"))?;
    let file_name = path
        .file_name()
        .ok_or_else(|| "package installation lock path has no file name".to_string())?
        .to_string_lossy();
    let temp = parent.join(format!(".{file_name}.tmp.{}", std::process::id()));
    let bytes = serde_json::to_vec_pretty(lock)
        .map_err(|error| format!("序列化 package installation lock 失败: {error}"))?;
    fs::write(&temp, bytes)
        .map_err(|error| format!("写入 package installation lock 临时文件失败: {error}"))?;
    if path.is_file() {
        fs::copy(path, package_installation_lock_backup_path(path))
            .map_err(|error| format!("保存 package installation lock 备份失败: {error}"))?;
    }
    if let Err(error) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(format!("原子切换 package installation lock 失败: {error}"));
    }
    Ok(())
}

fn write_package_installation_lock_without_backup(
    path: &Path,
    lock: &PackageInstallationLock,
) -> Result<(), String> {
    lock.validate()?;
    let parent = path
        .parent()
        .ok_or_else(|| "package installation lock path has no parent".to_string())?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("创建 package installation lock 目录失败: {error}"))?;
    let file_name = path
        .file_name()
        .ok_or_else(|| "package installation lock path has no file name".to_string())?
        .to_string_lossy();
    let temp = parent.join(format!(".{file_name}.rollback.{}", std::process::id()));
    let bytes = serde_json::to_vec_pretty(lock)
        .map_err(|error| format!("序列化 package installation lock 失败: {error}"))?;
    fs::write(&temp, bytes)
        .map_err(|error| format!("写入回滚 package installation lock 临时文件失败: {error}"))?;
    if let Err(error) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(format!(
            "原子切换回滚 package installation lock 失败: {error}"
        ));
    }
    Ok(())
}

pub fn package_installation_lock_backup_path(path: &Path) -> PathBuf {
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| PACKAGE_INSTALLATION_LOCK_FILE.to_string());
    path.with_file_name(format!(".{file_name}.bak"))
}

pub fn package_installation_lock_path(data_dir: &Path) -> PathBuf {
    data_dir
        .join("packages")
        .join(PACKAGE_INSTALLATION_LOCK_FILE)
}

pub(crate) fn validate_bundle_manifest(manifest: &PackageBundleManifest) -> Result<(), String> {
    if manifest.schema_version != PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION {
        return Err("功能包清单版本不兼容，请安装与当前 Core 配套的归档".into());
    }
    if manifest.version.trim().is_empty()
        || !manifest
            .version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
        || matches!(manifest.version.as_str(), "." | "..")
        || manifest.package_ids.is_empty()
        || manifest.package_ids.iter().collect::<HashSet<_>>().len() != manifest.package_ids.len()
    {
        return Err("package bundle manifest header is invalid".into());
    }
    validate_core_library_requirements(&manifest.required_core_libraries)?;
    let mut paths = HashSet::new();
    for file in &manifest.files {
        if !paths.insert(file.path.as_str())
            || matches!(
                file.path.as_str(),
                PACKAGE_BUNDLE_MANIFEST_FILE
                    | PACKAGE_BUNDLE_SIGNATURE_FILE
                    | PACKAGE_ROLLBACK_LOCK_FILE
            )
            || !valid_relative_path(&file.path)
            || !valid_sha256(&file.sha256)
            || Path::new(&file.path)
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(core_library_name)
        {
            return Err(format!(
                "package bundle file entry is invalid: {}",
                file.path
            ));
        }
    }
    for package in manifest
        .package_ids
        .iter()
        .filter_map(|id| capability_package_entry_ref(id))
    {
        for name in &package.external_binaries {
            let filename = crate::release::external_binary_filename(name, cfg!(windows));
            let path = format!("bin/services/{filename}");
            if !paths.contains(path.as_str()) {
                return Err(format!("package bundle is missing {path}"));
            }
        }
    }
    Ok(())
}

fn copy_bundle_files(
    source: &Path,
    destination: &Path,
    files: &[PackageBundleFile],
) -> Result<(), String> {
    use std::io::{Read, Write};
    for file in files {
        let source_path = source.join(&file.path);
        let metadata = fs::symlink_metadata(&source_path)
            .map_err(|error| format!("读取 package bundle 文件失败 {}: {error}", file.path))?;
        if !metadata.is_file() {
            return Err(format!("package bundle 文件不是普通文件: {}", file.path));
        }
        let destination_path = destination.join(&file.path);
        if let Some(parent) = destination_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("创建 package bundle 文件目录失败: {error}"))?;
        }
        let mut input = fs::File::open(&source_path)
            .map_err(|error| format!("读取 package bundle 文件失败 {}: {error}", file.path))?;
        let mut output = fs::File::create(&destination_path)
            .map_err(|error| format!("写入 package bundle 文件失败 {}: {error}", file.path))?;
        let mut hasher = Sha256::new();
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            let count = input
                .read(&mut buffer)
                .map_err(|error| format!("读取 package bundle 文件失败 {}: {error}", file.path))?;
            if count == 0 {
                break;
            }
            hasher.update(&buffer[..count]);
            output
                .write_all(&buffer[..count])
                .map_err(|error| format!("写入 package bundle 文件失败 {}: {error}", file.path))?;
        }
        if format!("{:x}", hasher.finalize()) != file.sha256.to_ascii_lowercase() {
            return Err(format!("package bundle 文件 SHA-256 不匹配: {}", file.path));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if metadata.permissions().mode() & 0o111 != 0 {
                0o755
            } else {
                0o644
            };
            output
                .set_permissions(fs::Permissions::from_mode(mode))
                .map_err(|error| format!("设置 package bundle 权限失败 {}: {error}", file.path))?;
        }
        output
            .sync_all()
            .map_err(|error| format!("保存 package bundle 文件失败 {}: {error}", file.path))?;
    }
    Ok(())
}

fn validate_bundle_source_files(
    source: &Path,
    manifest: &PackageBundleManifest,
) -> Result<(), String> {
    let declared = manifest
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect::<HashSet<_>>();
    let mut pending = vec![source.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory)
            .map_err(|error| format!("读取 package bundle 目录失败: {error}"))?
        {
            let entry = entry.map_err(|error| format!("读取 package bundle 条目失败: {error}"))?;
            let file_type = entry
                .file_type()
                .map_err(|error| format!("读取 package bundle 条目类型失败: {error}"))?;
            if file_type.is_symlink() {
                return Err(format!(
                    "package bundle 不允许符号链接: {}",
                    entry.path().display()
                ));
            }
            if file_type.is_dir() {
                pending.push(entry.path());
                continue;
            }
            if !file_type.is_file() {
                return Err(format!(
                    "package bundle 条目不是普通文件: {}",
                    entry.path().display()
                ));
            }
            let relative = entry
                .path()
                .strip_prefix(source)
                .map_err(|_| "package bundle 文件不在源目录内".to_string())?
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            let metadata_file = matches!(
                relative.as_str(),
                PACKAGE_BUNDLE_MANIFEST_FILE | PACKAGE_BUNDLE_SIGNATURE_FILE
            );
            if !metadata_file && !declared.contains(relative.as_str()) {
                return Err(format!("package bundle 包含未声明文件: {relative}"));
            }
        }
    }
    Ok(())
}

fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn builtin_installation_lock(
    use_compiled_core: bool,
) -> Result<Option<PackageInstallationLock>, String> {
    let (ids, version, manifest_sha256) = if let Some(path) = crate::release_manifest_path()? {
        let bytes =
            fs::read(&path).map_err(|error| format!("读取 core release manifest 失败: {error}"))?;
        let manifest: crate::ReleaseManifest =
            serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
        let mut ids: Vec<_> = manifest.selected_package_ids()?.into_iter().collect();
        ids.sort();
        (ids, manifest.version, sha256_bytes(&bytes))
    } else if use_compiled_core {
        (
            resolve_capability_package_set(&[])?.packages,
            env!("CARGO_PKG_VERSION").into(),
            sha256_bytes(a4n_capability_catalog::CAPABILITY_PACKAGE_CATALOG_JSON.as_bytes()),
        )
    } else {
        return Ok(None);
    };
    let lock = PackageInstallationLock {
        schema_version: PACKAGE_INSTALLATION_LOCK_SCHEMA_VERSION,
        packages: ids
            .into_iter()
            .map(|id| PackageInstallationEntry {
                id,
                version: version.clone(),
                root: BUILTIN_PACKAGE_ROOT.into(),
                manifest_sha256: manifest_sha256.clone(),
            })
            .collect(),
    };
    lock.validate()?;
    Ok(Some(lock))
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn valid_relative_path(value: &str) -> bool {
    let path = Path::new(value);
    !path.is_absolute()
        && !value.contains('\\')
        && !value.contains(':')
        && !value
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resolve_capability_package_set;

    fn lock() -> PackageInstallationLock {
        PackageInstallationLock {
            schema_version: PACKAGE_INSTALLATION_LOCK_SCHEMA_VERSION,
            packages: vec![PackageInstallationEntry {
                id: "video".into(),
                version: "1.0.0".into(),
                root: "video/1.0.0".into(),
                manifest_sha256: "a".repeat(64),
            }],
        }
    }

    #[test]
    fn lock_requires_dependency_closure() {
        let error = lock().validate().unwrap_err();
        assert!(error.contains("missing dependency closure"));
    }

    fn bundled_lock(selection: &[&str], version: &str, manifest: char) -> PackageInstallationLock {
        PackageInstallationLock {
            schema_version: PACKAGE_INSTALLATION_LOCK_SCHEMA_VERSION,
            packages: resolve_capability_package_set(
                &selection
                    .iter()
                    .map(|id| (*id).to_string())
                    .collect::<Vec<_>>(),
            )
            .unwrap()
            .packages
            .into_iter()
            .map(|id| PackageInstallationEntry {
                id,
                version: version.into(),
                root: BUILTIN_PACKAGE_ROOT.into(),
                manifest_sha256: manifest.to_string().repeat(64),
            })
            .collect(),
        }
    }

    #[test]
    fn recovery_uses_the_current_core_manifest_and_keeps_optional_bundles() {
        let directory = tempfile::tempdir().unwrap();
        let store = PackageStore::new(directory.path());
        let mut previous = bundled_lock(&["ai-workflow", "embedding-api"], "1.0", 'a');
        for entry in &mut previous.packages {
            if matches!(
                entry.id.as_str(),
                "ai-workflow" | "embedding-api" | "embedding-api-provider"
            ) {
                entry.root = format!("bundles/{}", entry.id);
                let directory = store.root.join(&entry.root);
                fs::create_dir_all(&directory).unwrap();
                fs::write(directory.join("payload"), entry.id.as_bytes()).unwrap();
            }
        }
        let builtins = bundled_lock(&["qdrant-local"], "2.0", 'b');
        let _guard = store.acquire_lock().unwrap();
        assert_eq!(
            store.recover_with_builtins_locked(Some(&builtins)).unwrap(),
            Some((false, builtins.clone()))
        );
        write_package_installation_lock_atomic(&store.lock_path(), &previous).unwrap();
        let (changed, current) = store
            .recover_with_builtins_locked(Some(&builtins))
            .unwrap()
            .unwrap();
        assert!(changed);
        assert!(!current.package_ids().contains("ai-workflow"));
        assert!(!current.package_ids().contains("prompt-llm-provider"));
        for builtin in &builtins.packages {
            assert!(current.packages.contains(builtin));
        }
        for entry in previous
            .packages
            .iter()
            .filter(|entry| entry.id.starts_with("embedding-api"))
        {
            assert!(current.packages.contains(entry));
            assert!(store.root.join(&entry.root).join("payload").is_file());
        }
        assert!(store.root.join("bundles/ai-workflow/payload").is_file());
        assert_eq!(
            store.recover_with_builtins_locked(Some(&builtins)).unwrap(),
            Some((false, current.clone()))
        );
        // A backup from the previous release must be reconciled too.
        fs::write(store.lock_path(), "corrupted").unwrap();
        assert_eq!(
            store.recover_with_builtins_locked(Some(&builtins)).unwrap(),
            Some((true, current))
        );
    }

    #[test]
    fn rollback_uses_the_current_core_identity_for_a_bundled_target() {
        let mut previous = bundled_lock(&["ai-workflow"], "1.0", 'a');
        let bundled = bundled_lock(&["ai-workflow"], "2.0", 'b');
        let target = rollback_entry(&previous, Some(&bundled), "ai-workflow")
            .unwrap()
            .unwrap();
        assert_eq!(target.artifact_identity(), ("2.0", "b".repeat(64).as_str()));
        let without_ai = bundled_lock(&[], "2.0", 'b');
        assert!(rollback_entry(&previous, Some(&without_ai), "ai-workflow").is_err());
        let independent = previous
            .packages
            .iter_mut()
            .find(|entry| entry.id == "ai-workflow")
            .unwrap();
        independent.root = "bundles/ai-workflow".into();
        let independent = independent.clone();
        assert_eq!(
            rollback_entry(&previous, Some(&bundled), "ai-workflow").unwrap(),
            Some(&independent)
        );
    }

    #[test]
    fn recovery_retires_bundles_missing_their_workers_and_preserves_other_owners() {
        let directory = tempfile::tempdir().unwrap();
        let store = PackageStore::new(directory.path());
        let selection =
            resolve_capability_package_set(&["video", "canvas", "galgame"].map(str::to_owned))
                .unwrap();
        let mut lock = PackageInstallationLock {
            schema_version: PACKAGE_INSTALLATION_LOCK_SCHEMA_VERSION,
            packages: selection
                .packages
                .into_iter()
                .map(|id| PackageInstallationEntry {
                    id,
                    root: BUILTIN_PACKAGE_ROOT.into(),
                    version: "1".into(),
                    manifest_sha256: "a".repeat(64),
                })
                .collect(),
        };
        let extension = if cfg!(windows) { ".exe" } else { "" };
        let video_worker = format!("bin/a4n-video-record-worker{extension}");
        let galgame_worker = format!("bin/a4n-galgame-record-worker{extension}");
        for (id, file, expected_worker) in [
            (
                "video",
                "frontend/video/module.js",
                Some(video_worker.as_str()),
            ),
            (
                "galgame",
                "frontend/galgame/module.js",
                Some(galgame_worker.as_str()),
            ),
            ("video-provider", video_worker.as_str(), None),
        ] {
            let entry = lock
                .packages
                .iter_mut()
                .find(|entry| entry.id == id)
                .unwrap();
            entry.root = format!("bundles/old-{id}");
            let root = store.root.join(&entry.root);
            let payload = root.join(file);
            fs::create_dir_all(payload.parent().unwrap()).unwrap();
            fs::write(payload, b"original").unwrap();
            let mut manifest = PackageBundleManifest {
                schema_version: PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION,
                package_ids: vec![id.into()],
                version: entry.version.clone(),
                required_core_libraries: BTreeMap::new(),
                files: vec![PackageBundleFile {
                    path: file.into(),
                    sha256: sha256_bytes(b"original"),
                }],
            };
            assert!(validate_bundle_worker_ownership(&manifest).is_err());
            let bytes = serde_json::to_vec(&manifest).unwrap();
            fs::write(root.join(PACKAGE_BUNDLE_MANIFEST_FILE), &bytes).unwrap();
            entry.manifest_sha256 = sha256_bytes(&bytes);
            if let Some(worker) = expected_worker {
                manifest.files.push(PackageBundleFile {
                    path: worker.into(),
                    sha256: sha256_bytes(b"new"),
                });
            } else {
                manifest.files.clear();
            }
            validate_bundle_worker_ownership(&manifest).unwrap();
        }
        write_package_installation_lock_atomic(&store.lock_path(), &lock).unwrap();
        let (migrated, installed) = store.recover().unwrap().unwrap();
        assert!(migrated);
        let mut expected = lock.package_ids();
        expected.remove("video");
        expected.remove("galgame");
        assert_eq!(installed.package_ids(), expected);
        assert!(
            store
                .resolve_binary("a4n-video-record-worker")
                .unwrap()
                .is_none()
        );
        assert_eq!(
            fs::read(
                store
                    .root
                    .join("bundles/old-video-provider")
                    .join(&video_worker)
            )
            .unwrap(),
            b"original"
        );
        assert_eq!(
            fs::read(
                store
                    .root
                    .join("bundles/old-galgame/frontend/galgame/module.js")
            )
            .unwrap(),
            b"original"
        );
        assert_eq!(store.recover().unwrap(), Some((false, installed)));
    }

    #[test]
    fn lock_round_trip_is_atomic() {
        let temp = tempfile::tempdir().unwrap();
        let packages = resolve_capability_package_set(&["video".into()])
            .unwrap()
            .packages;
        let lock = PackageInstallationLock {
            schema_version: PACKAGE_INSTALLATION_LOCK_SCHEMA_VERSION,
            packages: packages
                .into_iter()
                .enumerate()
                .map(|(index, id)| PackageInstallationEntry {
                    id: id.clone(),
                    version: "1.0.0".into(),
                    root: format!("{id}/1.0.0"),
                    manifest_sha256: format!("{index:064x}"),
                })
                .collect(),
        };
        let store = PackageStore::new(temp.path());
        let path = store.lock_path();
        write_package_installation_lock_atomic(&path, &lock).unwrap();
        assert_eq!(
            load_package_installation_lock(&path).unwrap(),
            Some(lock.clone())
        );
        let mut updated = lock.clone();
        updated.packages[0].version = "2.0.0".into();
        write_package_installation_lock_atomic(&path, &updated).unwrap();
        fs::write(&path, b"corrupted").unwrap();
        let (recovered, recovered_lock) = store.recover().unwrap().unwrap();
        assert!(recovered);
        assert_eq!(recovered_lock, lock);
        assert!(
            !path
                .with_file_name(format!(
                    ".{PACKAGE_INSTALLATION_LOCK_FILE}.tmp.{}",
                    std::process::id()
                ))
                .exists()
        );
    }

    #[test]
    fn recovery_retires_combined_vector_owner_without_relabeling_its_signature() {
        let directory = tempfile::tempdir().unwrap();
        let store = PackageStore::new(directory.path());
        let mut expected = PackageInstallationLock {
            schema_version: PACKAGE_INSTALLATION_LOCK_SCHEMA_VERSION,
            packages: resolve_capability_package_set(&[])
                .unwrap()
                .packages
                .into_iter()
                .map(|id| PackageInstallationEntry {
                    id,
                    version: "1.0.0".into(),
                    root: BUILTIN_PACKAGE_ROOT.into(),
                    manifest_sha256: "a".repeat(64),
                })
                .collect(),
        };
        for (id, root) in [
            ("lineage-view", "bundles/lineage"),
            ("source-snapshot-reader", "bundles/snapshot"),
        ] {
            expected.packages.push(PackageInstallationEntry {
                id: id.into(),
                version: "2.0.0".into(),
                root: root.into(),
                manifest_sha256: "a".repeat(64),
            });
        }
        let mut previous = expected.clone();
        let combined = store.root.join("bundles/legacy-vector");
        fs::create_dir_all(&combined).unwrap();
        fs::write(
            combined.join("previous-signature"),
            b"unchanged old signature",
        )
        .unwrap();
        for (id, root) in [
            ("vector-provider", "bundles/legacy-vector"),
            ("vector-rag", "bundles/vector-ui"),
        ] {
            previous.packages.push(PackageInstallationEntry {
                id: id.into(),
                version: "1.0.0".into(),
                root: root.into(),
                manifest_sha256: "b".repeat(64),
            });
        }
        let path = store.lock_path();
        fs::write(&path, serde_json::to_vec(&previous).unwrap()).unwrap();

        assert_eq!(store.recover().unwrap(), Some((true, expected.clone())));
        assert_eq!(
            load_package_installation_lock(&path).unwrap(),
            Some(expected.clone())
        );
        assert_eq!(store.recover().unwrap(), Some((false, expected.clone())));
        assert_eq!(
            fs::read(combined.join("previous-signature")).unwrap(),
            b"unchanged old signature"
        );

        fs::write(&path, b"interrupted lock write").unwrap();
        assert_eq!(store.recover().unwrap(), Some((true, expected.clone())));

        for id in ["rag-provider", "vector-rag"] {
            expected.packages.push(PackageInstallationEntry {
                id: id.into(),
                version: "2.0.0".into(),
                root: format!("bundles/{id}"),
                manifest_sha256: "c".repeat(64),
            });
        }
        let mut previous = expected.clone();
        previous.packages.push(PackageInstallationEntry {
            id: "embedding-provider".into(),
            version: "1.0.0".into(),
            root: "bundles/legacy-vector".into(),
            manifest_sha256: "b".repeat(64),
        });
        let content = directory.path().join("chapter.txt");
        fs::write(&content, "保留正文").unwrap();
        fs::write(&path, serde_json::to_vec(&previous).unwrap()).unwrap();
        assert_eq!(store.recover().unwrap(), Some((true, expected)));
        assert_eq!(fs::read_to_string(content).unwrap(), "保留正文");
        assert_eq!(
            fs::read(combined.join("previous-signature")).unwrap(),
            b"unchanged old signature"
        );
    }

    #[test]
    fn package_store_installs_only_hashed_bundle_files() {
        let source = tempfile::tempdir().unwrap();
        let payload = b"worker binary";
        fs::create_dir_all(source.path().join("bin")).unwrap();
        fs::write(source.path().join("bin/worker"), payload).unwrap();
        let package_ids = resolve_capability_package_set(&["video".into()])
            .unwrap()
            .packages;
        let manifest = PackageBundleManifest {
            schema_version: PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION,
            package_ids,
            version: "2.0.0".into(),
            required_core_libraries: BTreeMap::new(),
            files: vec![PackageBundleFile {
                path: "bin/worker".into(),
                sha256: sha256_bytes(payload),
            }],
        };
        fs::write(
            source.path().join(PACKAGE_BUNDLE_MANIFEST_FILE),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        let data_dir = tempfile::tempdir().unwrap();
        let store = PackageStore::new(data_dir.path());
        let undeclared = source.path().join("bin/unselected");
        fs::write(&undeclared, b"unselected").unwrap();
        let error = store.install_bundle(source.path()).unwrap_err();
        assert!(error.contains("未声明文件: bin/unselected"), "{error}");
        assert!(store.load_lock().unwrap().is_none());
        fs::remove_file(undeclared).unwrap();
        let lock = store.install_bundle(source.path()).unwrap();
        assert!(lock.package_ids().contains("video"));
        assert!(
            data_dir
                .path()
                .join("packages/bundles/2.0.0/bin/worker")
                .is_file()
        );
        let lock = store.remove_package("video").unwrap();
        assert!(!lock.package_ids().contains("video"));
        assert!(
            data_dir
                .path()
                .join("packages/bundles/2.0.0/bin/worker")
                .is_file()
        );
    }

    #[test]
    fn package_store_does_not_skip_new_package_when_dependency_version_matches() {
        let data_dir = tempfile::tempdir().unwrap();
        let store = PackageStore::new(data_dir.path());
        let core = tempfile::tempdir().unwrap();
        fs::write(core.path().join("payload"), b"core").unwrap();
        let core_ids = resolve_capability_package_set(&["platform".into()])
            .unwrap()
            .packages;
        let core_manifest = PackageBundleManifest {
            schema_version: PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION,
            package_ids: core_ids,
            version: "1.0.0".into(),
            required_core_libraries: BTreeMap::new(),
            files: vec![PackageBundleFile {
                path: "payload".into(),
                sha256: sha256_bytes(b"core"),
            }],
        };
        fs::write(
            core.path().join(PACKAGE_BUNDLE_MANIFEST_FILE),
            serde_json::to_vec(&core_manifest).unwrap(),
        )
        .unwrap();
        store.install_bundle(core.path()).unwrap();

        let media = tempfile::tempdir().unwrap();
        fs::write(media.path().join("payload"), b"media").unwrap();
        let media_manifest = PackageBundleManifest {
            schema_version: PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION,
            package_ids: resolve_capability_package_set(&["video".into()])
                .unwrap()
                .packages,
            version: "1.0.0".into(),
            required_core_libraries: BTreeMap::new(),
            files: vec![PackageBundleFile {
                path: "payload".into(),
                sha256: sha256_bytes(b"media"),
            }],
        };
        fs::write(
            media.path().join(PACKAGE_BUNDLE_MANIFEST_FILE),
            serde_json::to_vec(&media_manifest).unwrap(),
        )
        .unwrap();
        let lock = store.install_bundle(media.path()).unwrap();
        assert!(lock.package_ids().contains("video"));
        assert!(lock.package_ids().contains("platform"));
        assert!(
            lock.packages
                .iter()
                .find(|package| package.id == "video")
                .is_some_and(|package| package.root != "bundles/1.0.0")
        );
    }

    #[test]
    fn signed_install_checks_manifest_identity_and_signature() {
        let source = tempfile::tempdir().unwrap();
        let package_ids = resolve_capability_package_set(&["platform".into()])
            .unwrap()
            .packages;
        let mut manifest = PackageBundleManifest {
            schema_version: PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION,
            package_ids,
            version: "4.0.0".into(),
            required_core_libraries: BTreeMap::new(),
            files: Vec::new(),
        };
        let original = sha256_bytes(&serde_json::to_vec(&manifest).unwrap());
        manifest.version = "5.0.0".into();
        let bytes = serde_json::to_vec(&manifest).unwrap();
        fs::write(source.path().join(PACKAGE_BUNDLE_MANIFEST_FILE), &bytes).unwrap();
        let data_dir = tempfile::tempdir().unwrap();
        let store = PackageStore::new(data_dir.path());
        let error = store
            .install_signed_bundle(source.path(), &original)
            .unwrap_err();
        assert!(error.contains("清单哈希"));
        let error = store
            .install_signed_bundle(source.path(), &sha256_bytes(&bytes))
            .unwrap_err();
        assert!(error.contains("签名"));
        assert!(store.load_lock().unwrap().is_none());
    }

    #[test]
    fn rollback_restores_the_exact_artifact_among_three_builds_of_one_version() {
        let data_dir = tempfile::tempdir().unwrap();
        let store = PackageStore::new(data_dir.path());
        let package_ids = resolve_capability_package_set(&["platform".into()])
            .unwrap()
            .packages;
        let [first, second, third] = [b"first".as_slice(), b"second", b"third"].map(|payload| {
            let source = tempfile::tempdir().unwrap();
            fs::write(source.path().join("payload"), payload).unwrap();
            let manifest = PackageBundleManifest {
                schema_version: PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION,
                package_ids: package_ids.clone(),
                version: "1.0.0".into(),
                required_core_libraries: BTreeMap::new(),
                files: vec![PackageBundleFile {
                    path: "payload".into(),
                    sha256: sha256_bytes(payload),
                }],
            };
            fs::write(
                source.path().join(PACKAGE_BUNDLE_MANIFEST_FILE),
                serde_json::to_vec(&manifest).unwrap(),
            )
            .unwrap();
            store
                .install_bundle(source.path())
                .unwrap()
                .packages
                .into_iter()
                .find(|package| package.id == "platform")
                .unwrap()
        });
        let current = store.load_lock().unwrap();
        let error = store
            .rollback_last_install("platform", Some(first.artifact_identity()))
            .unwrap_err();
        assert!(error.contains("回滚目标"));
        assert_eq!(store.load_lock().unwrap(), current);

        assert_eq!(
            store.rollback_target("platform").unwrap(),
            Some(second.clone())
        );
        let restored = store
            .rollback_last_install("platform", Some(second.artifact_identity()))
            .unwrap();
        assert!(restored.packages.contains(&second));
        assert!(!store.root.join(third.root).exists());
        let restored = store
            .rollback_last_install("platform", Some(first.artifact_identity()))
            .unwrap();
        assert!(restored.packages.contains(&first));
        assert!(!store.root.join(second.root).exists());
    }

    #[test]
    fn bundle_manifest_rejects_traversal_and_tampered_files() {
        let invalid = PackageBundleManifest {
            schema_version: PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION,
            package_ids: vec!["platform".into()],
            version: "1.0.0".into(),
            required_core_libraries: BTreeMap::new(),
            files: vec![PackageBundleFile {
                path: "../outside".into(),
                sha256: "a".repeat(64),
            }],
        };
        assert!(validate_bundle_manifest(&invalid).is_err());

        let source = tempfile::tempdir().unwrap();
        fs::write(source.path().join("payload"), b"actual").unwrap();
        let package_ids = resolve_capability_package_set(&["video".into()])
            .unwrap()
            .packages;
        let manifest = PackageBundleManifest {
            schema_version: PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION,
            package_ids,
            version: "3.0.0".into(),
            required_core_libraries: BTreeMap::new(),
            files: vec![PackageBundleFile {
                path: "payload".into(),
                sha256: sha256_bytes(b"expected"),
            }],
        };
        fs::write(
            source.path().join(PACKAGE_BUNDLE_MANIFEST_FILE),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        let data_dir = tempfile::tempdir().unwrap();
        assert!(
            PackageStore::new(data_dir.path())
                .install_bundle(source.path())
                .is_err()
        );
    }
}
#[cfg(test)]
mod transaction_tests {
    use super::*;

    #[test]
    fn optional_bundle_uses_installed_core_without_replacing_it() {
        let root = tempfile::tempdir().unwrap();
        let store = PackageStore::new(root.path());
        install_test_bundle(&store, "platform", "1.0.0");
        let before =
            install_test_package_ids(&store, vec!["source-snapshot-reader".into()], "1.1.0");
        let source = tempfile::tempdir().unwrap();
        let manifest = PackageBundleManifest {
            schema_version: PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION,
            package_ids: vec!["lineage-view".into()],
            version: "2.0.0".into(),
            required_core_libraries: BTreeMap::new(),
            files: vec![],
        };
        fs::write(
            source.path().join(PACKAGE_BUNDLE_MANIFEST_FILE),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        let after = store.install_bundle(source.path()).unwrap();
        for entry in &before.packages {
            assert_eq!(
                after
                    .packages
                    .iter()
                    .find(|candidate| candidate.id == entry.id),
                Some(entry)
            );
        }
        assert!(after.package_ids().contains("lineage-view"));
    }

    #[test]
    fn recovery_retires_media_without_the_snapshot_reader_and_keeps_bundle_files() {
        let root = tempfile::tempdir().unwrap();
        let store = PackageStore::new(root.path());
        let mut legacy = install_test_bundle(&store, "video", "1.0.0");
        legacy
            .packages
            .retain(|entry| entry.id != "source-snapshot-reader");
        fs::write(store.lock_path(), serde_json::to_vec(&legacy).unwrap()).unwrap();

        let (recovered, installed) = store.recover().unwrap().unwrap();
        assert!(recovered);
        assert!(!installed.package_ids().contains("video"));
        assert!(installed.package_ids().contains("novel-management"));
        assert!(store.root.join("bundles/1.0.0/payload").is_file());
        assert_eq!(store.recover().unwrap(), Some((false, installed)));
    }

    #[test]
    fn bundle_version_cannot_escape_the_package_store() {
        for version in ["../escape", "/tmp/escape", "..", "C:\\escape"] {
            let manifest = PackageBundleManifest {
                schema_version: PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION,
                package_ids: vec!["lineage-view".into()],
                version: version.into(),
                required_core_libraries: BTreeMap::new(),
                files: vec![],
            };
            assert!(validate_bundle_manifest(&manifest).is_err());
        }
    }

    fn install_test_bundle(
        store: &PackageStore,
        package: &str,
        version: &str,
    ) -> PackageInstallationLock {
        let package_ids = resolve_capability_package_set(&[package.into()])
            .unwrap()
            .packages;
        install_test_package_ids(store, package_ids, version)
    }

    fn install_test_package_ids(
        store: &PackageStore,
        package_ids: Vec<String>,
        version: &str,
    ) -> PackageInstallationLock {
        let source = tempfile::tempdir().unwrap();
        fs::write(source.path().join("payload"), version.as_bytes()).unwrap();
        let mut files = vec![PackageBundleFile {
            path: "payload".into(),
            sha256: sha256_bytes(version.as_bytes()),
        }];
        for name in package_ids
            .iter()
            .filter_map(|id| capability_package_entry_ref(id))
            .flat_map(|package| &package.workers)
        {
            let worker = stateful_worker_catalog_entry_ref(name).unwrap();
            let path = worker_bundle_path(&worker.binary);
            let executable = source.path().join(&path);
            fs::create_dir_all(executable.parent().unwrap()).unwrap();
            fs::write(executable, version.as_bytes()).unwrap();
            files.push(PackageBundleFile {
                path,
                sha256: sha256_bytes(version.as_bytes()),
            });
        }
        let manifest = PackageBundleManifest {
            schema_version: PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION,
            package_ids,
            version: version.into(),
            required_core_libraries: BTreeMap::new(),
            files,
        };
        fs::write(
            source.path().join(PACKAGE_BUNDLE_MANIFEST_FILE),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        store.install_bundle(source.path()).unwrap()
    }

    #[test]
    fn rollback_keeps_current_installation_when_target_requires_an_unavailable_runtime() {
        let directory = tempfile::tempdir().unwrap();
        let store = PackageStore::new(directory.path());
        let mut previous = install_test_bundle(&store, "platform", "1.0.0");
        let current = install_test_bundle(&store, "platform", "2.0.0");
        let previous_manifest = store
            .root
            .join("bundles/1.0.0")
            .join(PACKAGE_BUNDLE_MANIFEST_FILE);
        let mut manifest: PackageBundleManifest =
            serde_json::from_slice(&fs::read(&previous_manifest).unwrap()).unwrap();
        manifest
            .required_core_libraries
            .insert("libstd-0000000000000000.so".into(), "a".repeat(64));
        let bytes = serde_json::to_vec(&manifest).unwrap();
        fs::write(previous_manifest, &bytes).unwrap();
        for entry in &mut previous.packages {
            entry.manifest_sha256 = sha256_bytes(&bytes);
        }
        fs::write(
            store
                .root
                .join("bundles/2.0.0")
                .join(PACKAGE_ROLLBACK_LOCK_FILE),
            serde_json::to_vec(&previous).unwrap(),
        )
        .unwrap();

        let target = store.rollback_target("platform").unwrap().unwrap();
        let error = store
            .rollback_last_install("platform", Some(target.artifact_identity()))
            .unwrap_err();
        assert!(error.contains("libstd-0000000000000000.so"), "{error}");
        assert_eq!(store.load_lock().unwrap(), Some(current));
        assert!(store.root.join("bundles/2.0.0/payload").is_file());
    }

    #[test]
    fn removal_reclaims_exclusive_runtime_and_preserves_unrelated_rollback() {
        let root = tempfile::tempdir().unwrap();
        let store = PackageStore::new(root.path());
        install_test_bundle(&store, "platform", "1.0.0");
        for (id, version) in [
            ("embedding-local-provider", "2.0.0"),
            ("embedding-local-provider", "2.0.1"),
            ("embedding-local", "2.1.0"),
            ("embedding-api-provider", "3.0.0"),
            ("embedding-api", "3.1.0"),
            ("source-snapshot-reader", "3.2.0"),
            ("lineage-view", "4.0.0"),
            ("lineage-view", "4.1.0"),
        ] {
            install_test_package_ids(&store, vec![id.into()], version);
        }
        let after = store.remove_package("embedding-local").unwrap();
        assert!(!after.package_ids().contains("embedding-local-provider"));
        for version in ["2.0.0", "2.0.1", "2.1.0"] {
            assert!(!store.root.join("bundles").join(version).exists());
        }
        assert!(after.package_ids().contains("embedding-api-provider"));
        assert!(store.root.join("bundles/3.0.0/payload").is_file());

        fs::write(store.lock_path(), b"damaged lock").unwrap();
        assert_eq!(store.recover().unwrap(), Some((true, after)));
        let target = store.rollback_target("lineage-view").unwrap().unwrap();
        let restored = store
            .rollback_last_install("lineage-view", Some(target.artifact_identity()))
            .unwrap();
        assert!(
            restored
                .packages
                .iter()
                .any(|entry| entry.id == "lineage-view" && entry.version == "4.0.0")
        );
        assert!(store.root.join("bundles/4.0.0/payload").is_file());
    }

    #[test]
    fn removal_preserves_runtime_used_by_a_second_package() {
        let root = tempfile::tempdir().unwrap();
        let store = PackageStore::new(root.path());
        let shared = install_test_bundle(&store, "video", "1.0.0");
        install_test_package_ids(&store, vec!["canvas".into()], "2.0.0");
        let after = store.remove_package("video").unwrap();
        for id in ["video-provider", "image-provider", "media-runtime"] {
            assert_eq!(
                after.packages.iter().find(|entry| entry.id == id),
                shared.packages.iter().find(|entry| entry.id == id)
            );
            assert!(after.package_ids().contains(id));
        }
        assert!(store.root.join("bundles/1.0.0/payload").is_file());
    }

    #[test]
    fn rollback_does_not_revert_later_changes_to_another_package() {
        let root = tempfile::tempdir().unwrap();
        let store = PackageStore::new(root.path());
        install_test_bundle(&store, "platform", "1.0.0");
        install_test_bundle(&store, "video", "2.0.0");
        install_test_bundle(&store, "video", "3.0.0");
        install_test_bundle(&store, "manga", "4.0.0");
        let target = store.rollback_target("video").unwrap().unwrap();
        let restored = store
            .rollback_last_install("video", Some(target.artifact_identity()))
            .unwrap();
        for (id, expected) in [
            ("video", "2.0.0"),
            ("manga", "4.0.0"),
            ("platform", "4.0.0"),
        ] {
            assert_eq!(
                restored
                    .packages
                    .iter()
                    .find(|entry| entry.id == id)
                    .unwrap()
                    .version,
                expected
            );
        }
        assert_eq!(store.rollback_target("manga").unwrap(), None);
        let restored = store.rollback_last_install("manga", None).unwrap();
        assert!(!restored.package_ids().contains("manga"));
        for entry in &restored.packages {
            assert!(
                store
                    .root
                    .join(&entry.root)
                    .join(PACKAGE_BUNDLE_MANIFEST_FILE)
                    .is_file(),
                "{}",
                entry.id
            );
        }
        assert_eq!(
            restored
                .packages
                .iter()
                .find(|entry| entry.id == "video")
                .unwrap()
                .version,
            "2.0.0"
        );
    }

    #[test]
    fn parallel_package_installs_keep_both_packages() {
        let root = tempfile::tempdir().unwrap();
        let store = PackageStore::new(root.path());
        install_test_bundle(&store, "platform", "1.0.0");
        std::thread::scope(|scope| {
            let first = store.clone();
            let second = store.clone();
            scope.spawn(move || install_test_bundle(&first, "video", "2.0.0"));
            scope.spawn(move || install_test_bundle(&second, "manga", "2.0.0"));
        });
        let installed = store.load_lock().unwrap().unwrap().package_ids();
        assert!(installed.contains("video"));
        assert!(installed.contains("manga"));
    }
}
