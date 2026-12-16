use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use a4n_api_contract::{
    admin::AdminPermission,
    package::{
        AvailablePackageSummary, InstallPackageBundleInput, InstallRegistryPackageInput,
        ListAvailablePackagesInput, PackageBundleInstallSummary, PackageId, PackageRegistrySummary,
    },
};
use a4n_error::AppError;
use a4n_process_catalog::{CapabilityIndex, verify_signed_capability_index};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

use crate::AppState;

const REGISTRY_URL_ENV: &str = "A4N_CAPABILITY_REGISTRY_URL";
pub const CAPABILITY_OFFLINE_DIR_ENV: &str = "A4N_CAPABILITY_OFFLINE_DIR";
const MAX_INDEX_BYTES: usize = 4 * 1024 * 1024;
const MAX_SIGNATURE_BYTES: usize = 4096;
const MAX_SNAPSHOT_BYTES: usize = 2 * (MAX_INDEX_BYTES + MAX_SIGNATURE_BYTES) + 128;
static REGISTRY_ACCESS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SignedIndexCache {
    bytes: Vec<u8>,
    signature: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignedIndexSnapshot {
    index: String,
    signature: String,
}

struct HostCompatibility {
    core_version: String,
    target: String,
    protocol_version: u32,
    offline_directory: Option<PathBuf>,
}

impl HostCompatibility {
    fn current() -> Result<Self, AppError> {
        let path = a4n_process_catalog::release_manifest_path().map_err(AppError::ConfigError)?;
        let manifest = path
            .as_deref()
            .map(a4n_process_catalog::load_release_manifest)
            .transpose()
            .map_err(AppError::ConfigError)?;
        Ok(Self {
            core_version: manifest
                .as_ref()
                .map(|manifest| manifest.version.clone())
                .unwrap_or_else(|| env!("CARGO_PKG_VERSION").into()),
            target: env!("A4N_BUILD_TARGET").into(),
            protocol_version: a4n_service_protocol::PROTOCOL_VERSION,
            offline_directory: a4n_config::optional_non_empty_env_path(CAPABILITY_OFFLINE_DIR_ENV)?
                .or_else(|| {
                    path.as_deref()
                        .and_then(Path::parent)
                        .map(|root| root.join("capabilities"))
                }),
        })
    }

    fn validate(&self, index: &CapabilityIndex, now: u64) -> Result<(), AppError> {
        index
            .validate_for_host(&self.core_version, &self.target, self.protocol_version, now)
            .map_err(AppError::ConfigError)
    }
}

struct RegistryIndex {
    index: CapabilityIndex,
    offline_directory: Option<PathBuf>,
}

pub(super) struct RegistryArchive<'a> {
    pub package: &'a a4n_process_catalog::CapabilityIndexPackage,
    pub local_path: Option<&'a Path>,
}

pub async fn list_available_packages(
    state: &AppState,
    user_id: i64,
    input: ListAvailablePackagesInput,
) -> Result<PackageRegistrySummary, AppError> {
    state
        .admin_read_application()
        .require_permission(user_id, AdminPermission::ManageSettings)
        .await?;
    let RegistryIndex { index, .. } = load_registry_index(state.data_dir(), input.refresh).await?;
    Ok(PackageRegistrySummary {
        core_version: index.core_version,
        target: index.target,
        expires_at: index.expires_at,
        packages: index
            .packages
            .into_iter()
            .filter_map(|package| {
                Some(AvailablePackageSummary {
                    package_id: PackageId::parse(&package.id)?,
                    version: package.version,
                    dependencies: package
                        .dependencies
                        .iter()
                        .filter_map(|id| PackageId::parse(id))
                        .collect(),
                })
            })
            .collect(),
    })
}

pub async fn install_registry_package(
    state: &AppState,
    user_id: i64,
    input: InstallRegistryPackageInput,
) -> Result<PackageBundleInstallSummary, AppError> {
    state
        .admin_read_application()
        .require_permission(user_id, AdminPermission::ManageSettings)
        .await?;
    if input.operation_id.trim().is_empty() || input.version.trim().is_empty() {
        return Err(AppError::InvalidArgument(
            "version 和 operation_id 不能为空".into(),
        ));
    }
    let _installation = super::BUNDLE_INSTALLATION.lock().await;
    let RegistryIndex {
        index,
        offline_directory,
    } = load_registry_index(state.data_dir(), false).await?;
    let package = index
        .packages
        .iter()
        .find(|package| package.id == input.package_id.as_str() && package.version == input.version)
        .ok_or_else(|| {
            AppError::InvalidArgument("签名索引不包含所选功能包版本，请刷新列表".into())
        })?;
    let ordered = index
        .installation_order(&package.id)
        .map_err(AppError::ConfigError)?;
    for package in &ordered {
        package
            .verify_required_core_libraries()
            .map_err(AppError::ConfigError)?;
    }
    let mut installed = a4n_process_catalog::PackageStore::new(state.data_dir())
        .load_lock()
        .map_err(AppError::ConfigError)?;
    let mut resume = input.resume;
    for package in ordered {
        if package.id != input.package_id.as_str()
            && installed.as_ref().is_some_and(|lock| {
                lock.packages
                    .iter()
                    .any(|entry| package.matches_installed(entry))
            })
        {
            continue;
        }
        let local_path = offline_directory
            .as_ref()
            .map(|root| offline_archive(root, &index.target, &package.id));
        let (mut bundle_input, temporary_root) = super::prepare_bundle_input(
            state,
            InstallPackageBundleInput {
                operation_id: Some(input.operation_id.clone()),
                bundle_path: None,
                bundle_url: Some(package.archive_url.clone()),
                bundle_sha256: Some(package.archive_sha256.clone()),
            },
            Some(RegistryArchive {
                package,
                local_path: local_path.as_deref(),
            }),
            resume,
        )
        .await?;
        resume = false;
        let root = bundle_input
            .bundle_path
            .as_deref()
            .map(Path::new)
            .expect("remote bundle must have a verified source directory");
        let manifest_bytes =
            std::fs::read(root.join(a4n_process_catalog::PACKAGE_BUNDLE_MANIFEST_FILE))
                .map_err(AppError::Io)?;
        if format!("{:x}", Sha256::digest(&manifest_bytes)) != package.manifest_sha256 {
            return Err(AppError::InvalidArgument(
                "bundle manifest 哈希与签名索引不一致".into(),
            ));
        }
        let manifest: a4n_process_catalog::PackageBundleManifest =
            serde_json::from_slice(&manifest_bytes)?;
        if manifest.version != package.version
            || manifest.package_ids != [package.id.clone()]
            || manifest.required_core_libraries != package.required_core_libraries
        {
            return Err(AppError::InvalidArgument(
                "bundle 与签名索引的包归属、版本或运行库要求不一致".into(),
            ));
        }
        let _lifecycle = state.package_lifecycle.lock().await;
        if PackageId::parse(&package.id).is_some() {
            if package.id != input.package_id.as_str() {
                bundle_input.operation_id = Some(format!("{}:{}", input.operation_id, package.id));
            }
            state
                .package_mutation_application()
                .install_bundle(user_id, bundle_input)
                .await?;
        } else {
            a4n_process_catalog::PackageStore::new(state.data_dir())
                .install_signed_bundle(root, &package.manifest_sha256)
                .map_err(AppError::ConfigError)?;
        }
        if let Some(operation_root) = temporary_root
            && let Err(error) = std::fs::remove_dir_all(operation_root)
        {
            tracing::warn!(error = %error, "清理已安装能力包的下载源失败");
        }
        installed = a4n_process_catalog::PackageStore::new(state.data_dir())
            .load_lock()
            .map_err(AppError::ConfigError)?;
    }
    Ok(PackageBundleInstallSummary {
        operation_id: input.operation_id,
        packages: vec![input.package_id],
        version: input.version,
    })
}

async fn load_registry_index(data_dir: &Path, refresh: bool) -> Result<RegistryIndex, AppError> {
    let _access = REGISTRY_ACCESS.lock().await;
    let compatibility = HostCompatibility::current()?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| AppError::ConfigError("系统时间无效".into()))?
        .as_secs();
    let url = match std::env::var(REGISTRY_URL_ENV) {
        Ok(configured) => validate_package_url(&configured)?,
        Err(std::env::VarError::NotPresent) => {
            if let Some(directory) = &compatibility.offline_directory
                && directory.try_exists().map_err(AppError::Io)?
            {
                let index = read_offline_index(directory, &compatibility, now)?;
                return Ok(RegistryIndex {
                    index,
                    offline_directory: Some(directory.clone()),
                });
            }
            let repository = option_env!("A4N_RELEASE_REPOSITORY").ok_or_else(|| {
                AppError::ConfigError(format!("尚未配置受信任能力索引 {REGISTRY_URL_ENV}"))
            })?;
            official_registry_url(repository, &compatibility)?
        }
        Err(error) => {
            return Err(AppError::ConfigError(format!(
                "读取能力索引配置失败: {error}"
            )));
        }
    };
    let cache_dir = data_dir.join("packages/registry");
    let cache_path = cache_dir.join(format!(
        "{:x}.json",
        Sha256::digest(url.as_str().as_bytes())
    ));
    let cached = read_signed_cache(&cache_path)?;
    let previous = cached
        .as_ref()
        .map(|cache| verify_signed_capability_index(&cache.bytes, &cache.signature))
        .transpose()
        .map_err(AppError::ConfigError)?;
    if !refresh
        && let Some(index) = &previous
        && index.expires_at > now
    {
        compatibility.validate(index, now)?;
        validate_archive_urls(index)?;
        return Ok(RegistryIndex {
            index: index.clone(),
            offline_directory: None,
        });
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(download_redirect_policy())
        .build()
        .map_err(|_| AppError::ConfigError("创建能力索引下载 Client 失败".into()))?;
    let signed = download_signed_index(&client, url).await?;
    let index = verify_signed_capability_index(&signed.bytes, &signed.signature)
        .map_err(AppError::ConfigError)?;
    compatibility.validate(&index, now)?;
    validate_archive_urls(&index)?;
    if let Some(previous) = previous {
        ensure_no_index_rollback(&previous, &index)?;
    }
    std::fs::create_dir_all(&cache_dir).map_err(AppError::Io)?;
    let pending = cache_dir.join(format!("{}.tmp", uuid::Uuid::new_v4()));
    std::fs::write(
        &pending,
        serde_json::to_vec(&signed).map_err(AppError::from)?,
    )
    .map_err(AppError::Io)?;
    std::fs::rename(&pending, &cache_path).map_err(AppError::Io)?;
    Ok(RegistryIndex {
        index,
        offline_directory: None,
    })
}

fn read_offline_index(
    directory: &Path,
    compatibility: &HostCompatibility,
    now: u64,
) -> Result<CapabilityIndex, AppError> {
    fn read(file: File, limit: usize) -> Result<Vec<u8>, AppError> {
        if !file.metadata().map_err(AppError::Io)?.is_file() {
            return Err(AppError::ConfigError("离线能力索引必须是普通文件".into()));
        }
        let mut bytes = Vec::new();
        file.take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(AppError::Io)?;
        if bytes.len() > limit {
            return Err(AppError::ConfigError("离线能力索引超过大小限制".into()));
        }
        Ok(bytes)
    }

    let name = format!("capabilities-{}.json", compatibility.target);
    let bytes = read(
        File::open(directory.join(&name)).map_err(AppError::Io)?,
        MAX_INDEX_BYTES,
    )?;
    let signature = String::from_utf8(read(
        File::open(directory.join(format!("{name}.sig"))).map_err(AppError::Io)?,
        MAX_SIGNATURE_BYTES,
    )?)
    .map_err(|_| AppError::ConfigError("离线能力索引签名必须是 UTF-8".into()))?;
    let mut index =
        verify_signed_capability_index(&bytes, &signature).map_err(AppError::ConfigError)?;
    compatibility.validate(&index, now)?;
    match File::open(directory.join("selection.json")) {
        Ok(file) => {
            let owners: Vec<String> =
                serde_json::from_slice(&read(file, MAX_INDEX_BYTES)?).map_err(AppError::from)?;
            retain_offline_selection(&mut index, &owners)?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(AppError::Io(error)),
    }
    for package in &index.packages {
        let archive = offline_archive(directory, &index.target, &package.id);
        let valid = match archive.metadata() {
            Ok(metadata) => metadata.is_file() && metadata.len() > 0,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => return Err(AppError::Io(error)),
        };
        if !valid {
            return Err(AppError::ConfigError(format!(
                "离线归档缺失或无效: {}",
                package.id
            )));
        }
    }
    Ok(index)
}

fn retain_offline_selection(
    index: &mut CapabilityIndex,
    owners: &[String],
) -> Result<(), AppError> {
    index
        .packages
        .retain(|package| owners.contains(&package.id));
    if owners.len() != index.packages.len() {
        return Err(AppError::ConfigError(
            "离线能力集合包含重复或未签名的归属".into(),
        ));
    }
    index.validate().map_err(AppError::ConfigError)
}

fn offline_archive(directory: &Path, target: &str, owner: &str) -> PathBuf {
    directory.join(format!("capability-{target}-{owner}.zip"))
}

fn ensure_no_index_rollback(
    previous: &CapabilityIndex,
    next: &CapabilityIndex,
) -> Result<(), AppError> {
    if previous.core_version == next.core_version
        && previous.target == next.target
        && (next.generated_at < previous.generated_at
            || (next.generated_at == previous.generated_at && next != previous))
    {
        return Err(AppError::ConfigError(
            "能力索引版本倒退或同一时间戳内容冲突".into(),
        ));
    }
    Ok(())
}

fn read_signed_cache(path: &Path) -> Result<Option<SignedIndexCache>, AppError> {
    match std::fs::metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(AppError::Io(error)),
        Ok(metadata) if metadata.len() > (MAX_INDEX_BYTES * 4 + MAX_SIGNATURE_BYTES * 4) as u64 => {
            return Err(AppError::ConfigError("能力索引缓存超过限制".into()));
        }
        _ => {}
    }
    serde_json::from_slice(&std::fs::read(path).map_err(AppError::Io)?)
        .map(Some)
        .map_err(AppError::from)
}

fn validate_archive_urls(index: &CapabilityIndex) -> Result<(), AppError> {
    for package in &index.packages {
        validate_package_url(&package.archive_url)?;
    }
    Ok(())
}

pub(super) fn validate_package_url(value: &str) -> Result<Url, AppError> {
    let url = Url::parse(value.trim())
        .map_err(|_| AppError::InvalidArgument("能力包 URL 无效".into()))?;
    let local_http = url.scheme() == "http"
        && url.host_str().is_some_and(|host| {
            host.trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
        });
    if (url.scheme() != "https" && !local_http)
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(AppError::InvalidArgument(
            "能力包 URL 需要 HTTPS，且不得包含凭据或 fragment；本机测试允许 loopback HTTP".into(),
        ));
    }
    Ok(url)
}

fn official_registry_url(
    repository: &str,
    compatibility: &HostCompatibility,
) -> Result<Url, AppError> {
    let parts = repository.split('/').collect::<Vec<_>>();
    if parts.len() != 2
        || parts.iter().any(|part| {
            part.is_empty()
                || matches!(*part, "." | "..")
                || !part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        })
    {
        return Err(AppError::ConfigError("构建声明的能力包发布仓库无效".into()));
    }
    let mut url =
        Url::parse("https://raw.githubusercontent.com").expect("constant registry origin");
    url.path_segments_mut()
        .expect("HTTPS origin has path segments")
        .extend([
            parts[0],
            parts[1],
            "refs",
            "heads",
            "a4n-capability-registry",
            &format!("v{}", compatibility.core_version),
            &format!("capabilities-{}.signed.json", compatibility.target),
        ]);
    Ok(url)
}

fn is_release_asset_redirect(previous: &[Url], target: &Url) -> bool {
    let [origin] = previous else {
        return false;
    };
    origin.scheme() == "https"
        && origin.host_str() == Some("github.com")
        && origin.port().is_none()
        && origin.path_segments().is_some_and(|segments| {
            matches!(
                segments.collect::<Vec<_>>().as_slice(),
                [_, _, "releases", "download", _, _]
            )
        })
        && target.scheme() == "https"
        && target.host_str() == Some("release-assets.githubusercontent.com")
        && target.port().is_none()
        && target.username().is_empty()
        && target.password().is_none()
}

pub(super) fn download_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if is_release_asset_redirect(attempt.previous(), attempt.url()) {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

async fn download_signed_index(
    client: &reqwest::Client,
    url: Url,
) -> Result<SignedIndexCache, AppError> {
    if url.path().ends_with(".signed.json") {
        let response = download_limited(client, url, MAX_SNAPSHOT_BYTES).await?;
        let snapshot: SignedIndexSnapshot = serde_json::from_slice(&response)?;
        if snapshot.index.len() > MAX_INDEX_BYTES || snapshot.signature.len() > MAX_SIGNATURE_BYTES
        {
            return Err(AppError::ConfigError("能力索引超过大小限制".into()));
        }
        return Ok(SignedIndexCache {
            bytes: snapshot.index.into_bytes(),
            signature: snapshot.signature,
        });
    }
    let mut signature_url = url.clone();
    signature_url.set_path(&format!("{}.sig", url.path()));
    let bytes = download_limited(client, url, MAX_INDEX_BYTES).await?;
    let signature =
        String::from_utf8(download_limited(client, signature_url, MAX_SIGNATURE_BYTES).await?)
            .map_err(|_| AppError::ConfigError("能力索引签名必须是 UTF-8".into()))?;
    Ok(SignedIndexCache { bytes, signature })
}

async fn download_limited(
    client: &reqwest::Client,
    url: Url,
    limit: usize,
) -> Result<Vec<u8>, AppError> {
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|_| AppError::ConfigError("下载能力索引失败".into()))?;
    if !response.status().is_success() {
        return Err(AppError::ConfigError(format!(
            "能力索引返回 HTTP {}",
            response.status()
        )));
    }
    if response
        .content_length()
        .is_some_and(|len| len > limit as u64)
    {
        return Err(AppError::ConfigError("能力索引超过大小限制".into()));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| AppError::ConfigError("读取能力索引失败".into()))?
    {
        if chunk.len() > limit.saturating_sub(bytes.len()) {
            return Err(AppError::ConfigError("能力索引超过大小限制".into()));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests;
