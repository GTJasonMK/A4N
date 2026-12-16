use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use crate::index::verify_signature_with_key;
use crate::installation::{
    BUILTIN_PACKAGE_ROOT, PACKAGE_BUNDLE_SIGNATURE_FILE, validate_bundle_manifest,
};
use crate::runtime_libraries::{verify_core_libraries, verify_file_sha256};
use crate::{
    CAPABILITY_PACKAGE_PUBLIC_KEY, CapabilityFrontendModule, CapabilityPackageSelection,
    PACKAGE_BUNDLE_MANIFEST_FILE, PackageBundleManifest, PackageStore, capability_package_catalog,
    resolve_capability_package_set, service_catalog, stateful_worker_catalog,
};

const MAX_FRONTEND_MODULE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
pub struct SignedFrontendModule {
    pub manifest: String,
    pub signature: String,
    pub source: String,
}

impl SignedFrontendModule {
    pub fn verify(
        &self,
        module: &CapabilityFrontendModule,
        manifest_sha256: &str,
    ) -> Result<(), String> {
        self.verify_with_key(module, manifest_sha256, CAPABILITY_PACKAGE_PUBLIC_KEY)
    }

    fn verify_with_key(
        &self,
        module: &CapabilityFrontendModule,
        manifest_sha256: &str,
        key: &str,
    ) -> Result<(), String> {
        if self.source.is_empty()
            || self.source.len() as u64 > MAX_FRONTEND_MODULE_BYTES
            || self.manifest.len() as u64 > MAX_FRONTEND_MODULE_BYTES
            || self.signature.len() > 16 * 1024
        {
            return Err("能力模块文件大小无效".into());
        }
        if sha256_bytes(self.manifest.as_bytes()) != manifest_sha256 {
            return Err("能力模块的清单哈希不匹配".into());
        }
        verify_signature_with_key(self.manifest.as_bytes(), &self.signature, key)?;
        let manifest: PackageBundleManifest =
            serde_json::from_str(&self.manifest).map_err(|error| error.to_string())?;
        validate_bundle_manifest(&manifest)?;
        if !manifest.package_ids.contains(&module.package_id) {
            return Err("能力模块的签名归属不匹配".into());
        }
        let path = frontend_module_path(module);
        let entry = manifest
            .files
            .iter()
            .find(|file| file.path == path)
            .ok_or_else(|| format!("package manifest 未声明资源: {path}"))?;
        if sha256_bytes(self.source.as_bytes()) != entry.sha256 {
            return Err("已安装能力模块哈希不匹配".into());
        }
        Ok(())
    }
}

fn frontend_module_path(module: &CapabilityFrontendModule) -> String {
    format!("frontend/{}/module.js", module.id)
}

fn read_bounded_text(path: &Path, max_bytes: u64) -> Result<String, String> {
    let mut text = String::new();
    fs::File::open(path)
        .and_then(|file| file.take(max_bytes + 1).read_to_string(&mut text))
        .map_err(|error| format!("读取能力模块文件失败: {error}"))?;
    if text.len() as u64 > max_bytes {
        return Err("能力模块文件大小超过限制".into());
    }
    Ok(text)
}

#[derive(Clone, Copy)]
enum OwnedPath<'a> {
    Binary,
    ExternalBinary,
    RuntimeFile(&'a str),
    ResourceDirectory(&'a str),
}

pub fn selected_worker_names_for_installation(
    data_dir: &Path,
) -> Result<Option<HashSet<String>>, String> {
    if let Some(selection) = installed_capabilities(data_dir)? {
        return Ok(Some(selection.workers.into_iter().collect()));
    }
    crate::selected_worker_names_from_release_manifest()
}

pub fn selected_service_names_for_installation(
    data_dir: &Path,
) -> Result<Option<HashSet<String>>, String> {
    if let Some(selection) = installed_capabilities(data_dir)? {
        return Ok(Some(selection.services.into_iter().collect()));
    }
    let Some(path) = crate::release_manifest_path()? else {
        return Ok(None);
    };
    let manifest = crate::load_release_manifest(&path)?;
    manifest.selected_package_ids()?;
    manifest.selected_service_names().map(Some)
}

fn installed_capabilities(data_dir: &Path) -> Result<Option<CapabilityPackageSelection>, String> {
    let Some(lock) = PackageStore::new(data_dir).load_lock()? else {
        return Ok(None);
    };
    let ids = lock
        .packages
        .into_iter()
        .map(|entry| entry.id)
        .collect::<Vec<_>>();
    resolve_capability_package_set(&ids).map(Some)
}

impl PackageStore {
    pub fn read_signed_frontend_module(
        &self,
        module: &CapabilityFrontendModule,
        manifest_sha256: &str,
    ) -> Result<Option<SignedFrontendModule>, String> {
        let _guard = self.acquire_lock()?;
        let Some((_, lock)) = self.recover_locked()? else {
            return Ok(None);
        };
        let Some(entry) = lock
            .packages
            .iter()
            .find(|entry| entry.id == module.package_id)
        else {
            return Ok(None);
        };
        if entry.root == BUILTIN_PACKAGE_ROOT || entry.manifest_sha256 != manifest_sha256 {
            return Ok(None);
        }
        let root = self
            .root
            .join(&entry.root)
            .canonicalize()
            .map_err(|error| error.to_string())?;
        let manifest = read_bounded_text(
            &root.join(PACKAGE_BUNDLE_MANIFEST_FILE),
            MAX_FRONTEND_MODULE_BYTES,
        )?;
        let path = root
            .join(frontend_module_path(module))
            .canonicalize()
            .map_err(|error| error.to_string())?;
        if !path.starts_with(&root) || !path.is_file() {
            return Err("已安装 package 资源校验失败".into());
        }
        let artifact = SignedFrontendModule {
            manifest,
            signature: read_bounded_text(&root.join(PACKAGE_BUNDLE_SIGNATURE_FILE), 16 * 1024)?,
            source: read_bounded_text(&path, MAX_FRONTEND_MODULE_BYTES)?,
        };
        artifact.verify(module, manifest_sha256)?;
        Ok(Some(artifact))
    }

    /// Resolve only files owned by an installed package, verifying the signed manifest and file bytes.
    pub fn resolve_binary(&self, name: &str) -> Result<Option<PathBuf>, String> {
        self.resolve_binary_with_signature_policy(name, true)
    }

    pub fn resolve_external_binary(&self, name: &str) -> Result<Option<PathBuf>, String> {
        if let Some(binary) = self.resolve_owned_file(name, OwnedPath::ExternalBinary, true)? {
            return Ok(Some(binary));
        }
        let Some(manifest_path) = crate::release_manifest_path()? else {
            return Ok(None);
        };
        let manifest = crate::load_release_manifest(&manifest_path)?;
        let packages = resolve_capability_package_set(&manifest.capability_packages)?;
        if !packages
            .external_binaries
            .iter()
            .any(|binary| binary == name)
        {
            return Ok(None);
        }
        manifest.selected_package_ids()?;
        let filename = crate::release::external_binary_filename(name, cfg!(windows));
        let runtime = manifest
            .runtime_files
            .iter()
            .find(|entry| entry.name == filename)
            .ok_or_else(|| format!("发布清单缺少外部程序 {filename}"))?;
        let expected_path = if let Some((app, _)) = manifest
            .binaries
            .iter()
            .find(|entry| entry.service == "host")
            .and_then(|entry| entry.path.split_once("/Contents/MacOS/"))
        {
            if !app.ends_with(".app") || app.contains(['/', '\\', ':']) {
                return Err("发布清单应用目录无效".into());
            }
            format!("{app}/Contents/Resources/{filename}")
        } else {
            format!("bin/services/{filename}")
        };
        if runtime.path != expected_path {
            return Err(format!("外部程序 {filename} 的发布路径无效"));
        }
        let root = manifest_path
            .parent()
            .ok_or("发布清单缺少根目录")?
            .canonicalize()
            .map_err(|error| error.to_string())?;
        let path = root
            .join(expected_path)
            .canonicalize()
            .map_err(|error| error.to_string())?;
        if !path.starts_with(root) {
            return Err("外部程序路径越过发布目录".into());
        }
        verify_file_sha256(&path, &runtime.sha256)?;
        Ok(Some(path))
    }

    pub fn resolve_runtime_file(
        &self,
        binary: &str,
        name: &str,
    ) -> Result<Option<PathBuf>, String> {
        if name.contains(['/', '\\', ':']) || name.is_empty() || matches!(name, "." | "..") {
            return Err("package runtime file name is invalid".into());
        }
        self.resolve_owned_file(binary, OwnedPath::RuntimeFile(name), true)
    }

    pub fn resolve_resource_directory(
        &self,
        binary: &str,
        directory: &str,
    ) -> Result<Option<PathBuf>, String> {
        if directory.contains(['/', '\\', ':'])
            || directory.is_empty()
            || matches!(directory, "." | "..")
        {
            return Err("package resource directory name is invalid".into());
        }
        self.resolve_owned_file(binary, OwnedPath::ResourceDirectory(directory), true)
    }

    fn resolve_binary_with_signature_policy(
        &self,
        name: &str,
        signed: bool,
    ) -> Result<Option<PathBuf>, String> {
        self.resolve_owned_file(name, OwnedPath::Binary, signed)
    }

    fn resolve_owned_file(
        &self,
        name: &str,
        selected: OwnedPath<'_>,
        signed: bool,
    ) -> Result<Option<PathBuf>, String> {
        if name.contains(['/', '\\', ':']) || name.is_empty() || matches!(name, "." | "..") {
            return Err("package binary name is invalid".into());
        }
        let binary_name = name.strip_suffix(".exe").unwrap_or(name);
        let workers = stateful_worker_catalog().map_err(|error| error.to_string())?;
        let services = service_catalog().map_err(|error| error.to_string())?;
        let owners = capability_package_catalog()
            .map_err(|error| error.to_string())?
            .into_iter()
            .filter(|package| {
                if matches!(selected, OwnedPath::ExternalBinary) {
                    return package
                        .external_binaries
                        .iter()
                        .any(|name| name == binary_name);
                }
                package.tools.iter().any(|tool| tool == binary_name)
                    || workers.iter().any(|worker| {
                        worker.launcher == binary_name && package.workers.contains(&worker.name)
                    })
                    || services.iter().any(|service| {
                        service.launcher == binary_name && package.services.contains(&service.name)
                    })
            })
            .map(|package| package.id)
            .collect::<HashSet<_>>();
        if owners.is_empty() {
            return Ok(None);
        }
        let _guard = self.acquire_lock()?;
        let Some((_, lock)) = self.recover_locked()? else {
            return Ok(None);
        };
        let executable = match selected {
            OwnedPath::RuntimeFile(name) | OwnedPath::ResourceDirectory(name) => name.into(),
            OwnedPath::ExternalBinary => {
                crate::release::external_binary_filename(binary_name, cfg!(windows))
            }
            OwnedPath::Binary if cfg!(windows) => format!("{binary_name}.exe"),
            OwnedPath::Binary => binary_name.into(),
        };
        let mut visited = HashSet::new();
        let mut resolved = None;
        let mut package_owns_binary = false;
        for entry in lock
            .packages
            .iter()
            .filter(|entry| owners.contains(&entry.id))
        {
            if entry.root == crate::installation::BUILTIN_PACKAGE_ROOT {
                continue;
            }
            package_owns_binary = true;
            if !visited.insert(entry.root.as_str()) {
                continue;
            }
            let root = self.root.join(&entry.root);
            let manifest = self.installed_bundle_manifest(entry, signed)?;
            let canonical_root = root.canonicalize().map_err(|error| error.to_string())?;
            for file in manifest.files.iter().filter(|file| match selected {
                OwnedPath::ExternalBinary => file.path == format!("bin/services/{executable}"),
                OwnedPath::ResourceDirectory(directory) => {
                    Path::new(&file.path).starts_with(directory)
                }
                _ => Path::new(&file.path).file_name() == Some(std::ffi::OsStr::new(&executable)),
            }) {
                let path = root.join(&file.path);
                let canonical = path
                    .canonicalize()
                    .map_err(|error| format!("解析已安装文件路径失败: {error}"))?;
                if !canonical.starts_with(&canonical_root) {
                    return Err("已安装文件越过 package 根目录".into());
                }
                verify_file_sha256(&canonical, &file.sha256)?;
                if matches!(selected, OwnedPath::Binary | OwnedPath::ExternalBinary) {
                    verify_core_libraries(&manifest.required_core_libraries, Some(&canonical))?;
                }
                let owned = if let OwnedPath::ResourceDirectory(directory) = selected {
                    let directory = root
                        .join(directory)
                        .canonicalize()
                        .map_err(|error| error.to_string())?;
                    if !directory.starts_with(&canonical_root) || !canonical.starts_with(&directory)
                    {
                        return Err("已安装资源越过 package 资源目录".into());
                    }
                    directory
                } else {
                    canonical
                };
                if resolved.as_ref().is_some_and(|previous| previous != &owned) {
                    return Err(format!("已安装 package 文件归属冲突: {executable}"));
                }
                resolved = Some(owned);
            }
            if let OwnedPath::ResourceDirectory(directory) = selected {
                let directory = root.join(directory);
                if directory.is_dir() {
                    require_declared_resource_files(&root, &directory, &manifest)?;
                }
            }
        }
        if package_owns_binary && resolved.is_none() {
            return Err(format!("已安装 package 缺少声明归属的文件: {executable}"));
        }
        Ok(resolved)
    }
}

fn sha256_bytes(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn require_declared_resource_files(
    root: &Path,
    directory: &Path,
    manifest: &PackageBundleManifest,
) -> Result<(), String> {
    let declared = manifest
        .files
        .iter()
        .map(|file| root.join(&file.path))
        .collect::<HashSet<_>>();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(path) = pending.pop() {
        for entry in std::fs::read_dir(&path).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            let kind = entry.file_type().map_err(|error| error.to_string())?;
            if kind.is_dir() {
                pending.push(entry.path());
            } else if !kind.is_file() || !declared.contains(&entry.path()) {
                return Err(format!(
                    "已安装资源包含未声明或非普通文件: {}",
                    entry.path().display()
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION, PackageBundleFile};

    #[test]
    fn external_program_is_required_and_verified_in_its_own_bundle() {
        let root = tempfile::tempdir().unwrap();
        let store = PackageStore::new(root.path().join("data"));
        let bundle = root.path().join("bundle");
        fs::create_dir_all(bundle.join("bin/services")).unwrap();
        let filename = crate::release::external_binary_filename("qdrant", cfg!(windows));
        let path = format!("bin/services/{filename}");
        let contents = b"pinned Qdrant";
        let mut manifest = PackageBundleManifest {
            schema_version: PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION,
            package_ids: resolve_capability_package_set(&["qdrant-local".into()])
                .unwrap()
                .packages,
            version: "1.0.0".into(),
            required_core_libraries: Default::default(),
            files: vec![],
        };
        assert!(
            validate_bundle_manifest(&manifest)
                .unwrap_err()
                .contains(&path)
        );
        manifest.files.push(PackageBundleFile {
            path: path.clone(),
            sha256: sha256_bytes(contents),
        });
        fs::write(bundle.join(&path), contents).unwrap();
        fs::write(
            bundle.join(PACKAGE_BUNDLE_MANIFEST_FILE),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        let lock = store.install_bundle(&bundle).unwrap();
        let installed = store
            .resolve_owned_file("qdrant", OwnedPath::ExternalBinary, false)
            .unwrap()
            .unwrap();
        assert!(installed.ends_with(&path));
        assert!(store.resolve_binary("qdrant").unwrap().is_none());
        fs::write(installed, b"tampered Qdrant").unwrap();
        assert!(
            store
                .resolve_owned_file("qdrant", OwnedPath::ExternalBinary, false)
                .unwrap_err()
                .contains("SHA-256")
        );
        assert!(lock.package_ids().contains("qdrant-local"));
    }

    #[test]
    fn frontend_module_verifies_manifest_identity_signature_owner_and_executed_bytes() {
        let key = "untrusted comment: minisign public key: 32197C493351AEF5\nRWT1rlEzSXwZMoqvvnfb3Bov77TF+S0PRqYAc5O8mp39Hcd6h1qCKIWF";
        let mut artifact = SignedFrontendModule {
            manifest: concat!(
                r#"{"schema_version":2,"package_ids":["video"],"version":"1.0.0","required_core_libraries":{},"files":[{"path":"frontend/video/module.js","sha256":"12bc7001bb725ea800f2bb6105d749195be8eb7cdf90f1ccad1acb82329b7770"}]}"#,
                "\n",
            ).into(),
            signature: concat!(
                "untrusted comment: signature from tauri secret key\n",
                "RUT1rlEzSXwZMhkUbqxDh0IkFqX7uuJWE0SLv75tq5Bef8KDARZdLR2rJDpXzEbhwKIqTXTLBhnPNgAPe3nyD8YSrZrOhtb3Rgc=\n",
                "trusted comment: timestamp:1796401126\tfile:frontend-module.json\n",
                "HRUH0zz2KA718+EJxotdSMnJ2IB5pNT94QgE/dswBtjnToQlBnnrgMmyPpKs9RYC7Qq7Y2pClFFrND0RzTUnCg==\n",
            ).into(),
            source: "export default function TestVideo() { return null; }\n".into(),
        };
        let modules = crate::capability_frontend_modules().unwrap();
        let video = modules.iter().find(|module| module.id == "video").unwrap();
        let canvas = modules.iter().find(|module| module.id == "canvas").unwrap();
        let manifest_sha256 = sha256_bytes(artifact.manifest.as_bytes());
        assert!(
            artifact
                .verify_with_key(video, &manifest_sha256, key)
                .is_ok()
        );
        assert!(artifact.verify(video, &manifest_sha256).is_err());
        assert!(
            artifact
                .verify_with_key(video, &"a".repeat(64), key)
                .is_err()
        );
        assert!(
            artifact
                .verify_with_key(canvas, &manifest_sha256, key)
                .is_err()
        );
        artifact.source.push(' ');
        assert!(
            artifact
                .verify_with_key(video, &manifest_sha256, key)
                .is_err()
        );
        artifact.source.pop();
        artifact.manifest.push(' ');
        let changed_sha256 = sha256_bytes(artifact.manifest.as_bytes());
        assert!(
            artifact
                .verify_with_key(video, &changed_sha256, key)
                .is_err()
        );
    }

    #[test]
    fn installed_workers_and_binary_resolution_follow_the_lock_and_reject_tampering() {
        let data = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        let selection = resolve_capability_package_set(&["video".into()]).unwrap();
        let executable = if cfg!(windows) {
            "a4n-video-record-worker.exe"
        } else {
            "a4n-video-record-worker"
        };
        let file_path = format!("bin/{executable}");
        std::fs::create_dir_all(source.path().join("bin")).unwrap();
        std::fs::write(source.path().join(&file_path), b"worker").unwrap();
        std::fs::write(source.path().join("bin/native-runtime.so"), b"runtime").unwrap();
        std::fs::create_dir_all(source.path().join("prompts/nested")).unwrap();
        std::fs::write(source.path().join("prompts/_registry.yaml"), b"registry").unwrap();
        std::fs::write(
            source.path().join("prompts/nested/template.md"),
            b"template",
        )
        .unwrap();
        let manifest = PackageBundleManifest {
            schema_version: PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION,
            version: "1.0.0".into(),
            package_ids: selection.packages,
            required_core_libraries: Default::default(),
            files: vec![
                PackageBundleFile {
                    path: file_path,
                    sha256: format!("{:x}", Sha256::digest(b"worker")),
                },
                PackageBundleFile {
                    path: "bin/native-runtime.so".into(),
                    sha256: format!("{:x}", Sha256::digest(b"runtime")),
                },
                PackageBundleFile {
                    path: "prompts/_registry.yaml".into(),
                    sha256: format!("{:x}", Sha256::digest(b"registry")),
                },
                PackageBundleFile {
                    path: "prompts/nested/template.md".into(),
                    sha256: format!("{:x}", Sha256::digest(b"template")),
                },
            ],
        };
        std::fs::write(
            source.path().join(PACKAGE_BUNDLE_MANIFEST_FILE),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        let store = PackageStore::new(data.path());
        store.install_bundle(source.path()).unwrap();
        let workers = selected_worker_names_for_installation(data.path())
            .unwrap()
            .unwrap();
        assert!(workers.contains("video-record-worker"));
        assert!(!workers.contains("manga-record-worker"));
        let services = selected_service_names_for_installation(data.path())
            .unwrap()
            .unwrap();
        assert!(services.contains("video"));
        assert!(!services.contains("embedding"));
        let runtime = store
            .resolve_owned_file(
                "a4n-video-record-worker",
                OwnedPath::RuntimeFile("native-runtime.so"),
                false,
            )
            .unwrap()
            .unwrap();
        assert_eq!(std::fs::read(&runtime).unwrap(), b"runtime");
        let resources = store
            .resolve_owned_file(
                "a4n-video-record-worker",
                OwnedPath::ResourceDirectory("prompts"),
                false,
            )
            .unwrap()
            .unwrap();
        assert_eq!(
            std::fs::read(resources.join("nested/template.md")).unwrap(),
            b"template"
        );
        assert!(
            store
                .resolve_resource_directory("a4n-video-record-worker", "prompts")
                .is_err()
        );
        assert!(
            store
                .resolve_resource_directory("a4n-video-record-worker", "../prompts")
                .is_err()
        );
        let unexpected = resources.join("untrusted.md");
        std::fs::write(&unexpected, b"not signed").unwrap();
        assert!(
            store
                .resolve_owned_file(
                    "a4n-video-record-worker",
                    OwnedPath::ResourceDirectory("prompts"),
                    false
                )
                .unwrap_err()
                .contains("未声明")
        );
        std::fs::remove_file(unexpected).unwrap();
        std::fs::write(resources.join("nested/template.md"), b"tampered").unwrap();
        assert!(
            store
                .resolve_owned_file(
                    "a4n-video-record-worker",
                    OwnedPath::ResourceDirectory("prompts"),
                    false
                )
                .unwrap_err()
                .contains("SHA-256")
        );
        assert!(
            store
                .resolve_owned_file(
                    "a4n-video-record-worker",
                    OwnedPath::RuntimeFile("missing.so"),
                    false
                )
                .is_err()
        );
        assert!(
            store
                .resolve_runtime_file("a4n-video-record-worker", "native-runtime.so")
                .is_err()
        );
        assert!(
            store
                .resolve_runtime_file("a4n-video-record-worker", "../native-runtime.so")
                .is_err()
        );
        std::fs::write(&runtime, b"tampered runtime").unwrap();
        assert!(
            store
                .resolve_owned_file(
                    "a4n-video-record-worker",
                    OwnedPath::RuntimeFile("native-runtime.so"),
                    false
                )
                .is_err()
        );
        let binary = store
            .resolve_binary_with_signature_policy("a4n-video-record-worker", false)
            .unwrap()
            .unwrap();
        assert!(
            store
                .resolve_binary_with_signature_policy("a4n-video-service", false)
                .is_err()
        );
        assert_eq!(std::fs::read(&binary).unwrap(), b"worker");
        assert!(store.resolve_binary("a4n-video-record-worker").is_err());
        std::fs::write(&binary, b"tampered").unwrap();
        assert!(
            store
                .resolve_binary_with_signature_policy("a4n-video-record-worker", false)
                .is_err()
        );
        assert!(store.resolve_binary("../a4n").is_err());
    }
}
