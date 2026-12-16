use a4n_api_contract::package::{
    GetPackageDownloadProgressInput, GetPackageOperationInput, InstallPackageBundleInput,
    ListPackageCommandAvailabilityInput, PackageBundleInstallSummary, PackageBundleRemoveSummary,
    PackageBundleRollbackSummary, PackageCommandAvailability, PackageDefinition,
    PackageDownloadProgressSummary, PackageDownloadState, PackageHealth, PackageHostState,
    PackageInstallationState, PackageLifecycleAction, PackageLifecycleState,
    PackageLifecycleSummary, PackageOverview, PackagePreferencesSummary, PackageReasonCode,
    RemovePackageBundleInput, RollbackPackageBundleInput, StartPackageLifecycleInput,
    UpdatePackagePreferencesInput,
};
use a4n_api_contract::{command_manifest::command_admission, package::PackageId};
use a4n_error::AppError;
use sha2::{Digest, Sha256};
use std::{
    fs::OpenOptions,
    io::{Seek, Write},
    path::{Component, Path, PathBuf},
    time::Duration,
};

use crate::AppState;

mod frontend;
mod registry;
pub use frontend::{FrontendModuleManifest, frontend_module_manifest, read_frontend_module};
pub use registry::{CAPABILITY_OFFLINE_DIR_ENV, install_registry_package, list_available_packages};
static BUNDLE_INSTALLATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[cfg(test)]
use std::io::Cursor;

pub async fn get_package_overview(state: &AppState) -> Result<Vec<PackageOverview>, AppError> {
    let mut overview = state.package_read_application().overview().await?;
    for package in &mut overview {
        if package.host_state == PackageHostState::Enabled
            && package.health == PackageHealth::Healthy
            && state
                .package_read_application()
                .owned_processes(package.package_id)
                .workers
                .iter()
                .any(|worker| !state.package_workers().is_available(worker))
        {
            package.health = PackageHealth::Unhealthy;
        }
    }
    Ok(overview)
}

pub async fn list_package_command_availability(
    state: &AppState,
    user_id: i64,
    input: ListPackageCommandAvailabilityInput,
) -> Result<Vec<PackageCommandAvailability>, AppError> {
    let mut availability = state
        .package_read_application()
        .list_command_availability(user_id, input)
        .await?;
    for command in &mut availability {
        check_command_worker(state, command);
    }
    Ok(availability)
}

pub async fn ensure_command_available(
    state: &AppState,
    user_id: i64,
    command: &str,
) -> Result<PackageCommandAvailability, AppError> {
    let availability = command_availability(state, user_id, command).await?;
    if availability.available {
        return Ok(availability);
    }
    Err(AppError::InvalidState {
        current: format!(
            "package_id={} reason_code={} status_version={}",
            availability.package_id.as_str(),
            availability.reason_code.as_str(),
            availability.status_version
        ),
        operation: format!("准入 Host command {}", availability.command),
    })
}

pub async fn command_availability(
    state: &AppState,
    user_id: i64,
    command: &str,
) -> Result<PackageCommandAvailability, AppError> {
    let mut availability = state
        .package_read_application()
        .command_availability(user_id, command)
        .await?;
    check_command_worker(state, &mut availability);
    Ok(availability)
}

fn check_command_worker(state: &AppState, availability: &mut PackageCommandAvailability) {
    if availability.available
        && command_admission(&availability.command)
            .and_then(|admission| admission.worker)
            .is_some_and(|worker| !state.package_workers().is_available(worker))
    {
        availability.available = false;
        availability.reason_code = PackageReasonCode::CapabilityUnavailable;
    }
}

pub(crate) async fn retain_command_worker_call(
    state: &AppState,
    command: &str,
) -> Result<crate::package_workers::ActiveWorkerCall, AppError> {
    let admission = command_admission(command)
        .ok_or_else(|| AppError::ConfigError(format!("命令 {command} 缺少功能包归属")))?;
    let worker = admission
        .worker
        .ok_or_else(|| AppError::ConfigError(format!("命令 {command} 缺少 Worker 归属")))?;
    let _lifecycle = state.package_lifecycle.lock().await;
    if !state
        .package_read_application()
        .execution_enabled(admission.package_id)
        .await?
    {
        return Err(AppError::InvalidState {
            current: format!("功能包 {} 当前禁止执行", admission.package_id.as_str()),
            operation: command.to_owned(),
        });
    }
    state.package_workers().retain_call(worker)
}

pub async fn start_package_lifecycle(
    state: &AppState,
    user_id: i64,
    input: StartPackageLifecycleInput,
) -> Result<PackageLifecycleSummary, AppError> {
    let _lifecycle = state.package_lifecycle.lock().await;
    let package_id = input.package_id;
    let action = input.action;
    if package_id == PackageId::QdrantLocal
        && action == PackageLifecycleAction::Disable
        && state.rag_uses_managed_qdrant()?
    {
        let previous = state
            .package_read_application()
            .operation(
                user_id,
                GetPackageOperationInput {
                    operation_id: input.operation_id.clone(),
                },
            )
            .await;
        match previous {
            Ok(_) => {}
            Err(AppError::NotFound(_)) => {
                return Err(AppError::InvalidState {
                    current: "向量检索正在使用本机 Qdrant".into(),
                    operation: "先停用向量检索，再停用本机 Qdrant".into(),
                });
            }
            Err(error) => return Err(error),
        }
    }
    let _agent_admission = if input.package_id == PackageId::Agent {
        Some(state.lock_agent_admission().await)
    } else {
        None
    };
    let summary = state
        .package_mutation_application()
        .start_lifecycle(
            user_id,
            StartPackageLifecycleInput {
                package_id,
                action,
                ..input
            },
        )
        .await?;
    if matches!(
        summary.state,
        PackageLifecycleState::Completed | PackageLifecycleState::Failed
    ) {
        return Ok(summary);
    }
    progress_package_lifecycle(state, &summary.operation_id, package_id, action).await?;
    state
        .package_read_application()
        .operation(
            user_id,
            GetPackageOperationInput {
                operation_id: summary.operation_id,
            },
        )
        .await
}

pub async fn install_package_bundle(
    state: &AppState,
    user_id: i64,
    mut input: InstallPackageBundleInput,
) -> Result<PackageBundleInstallSummary, AppError> {
    state
        .admin_read_application()
        .require_permission(
            user_id,
            a4n_api_contract::admin::AdminPermission::ManageSettings,
        )
        .await?;
    let _installation = BUNDLE_INSTALLATION.lock().await;
    if input.operation_id.is_none() {
        input.operation_id = Some(uuid::Uuid::new_v4().to_string());
    }
    let (input, temporary_root) = prepare_bundle_input(state, input, None, false).await?;
    let _lifecycle = state.package_lifecycle.lock().await;
    let result = state
        .package_mutation_application()
        .install_bundle(user_id, input)
        .await;
    if result.is_ok()
        && let Some(root) = temporary_root
    {
        if let Err(error) = std::fs::remove_dir_all(&root) {
            tracing::warn!(path = %root.display(), error = %error, "清理远程 package bundle 临时目录失败");
        }
    }
    result
}

const MAX_REMOTE_BUNDLE_BYTES: u64 = 512 * 1024 * 1024;

async fn prepare_bundle_input(
    state: &AppState,
    mut input: InstallPackageBundleInput,
    registry_archive: Option<registry::RegistryArchive<'_>>,
    resume: bool,
) -> Result<(InstallPackageBundleInput, Option<PathBuf>), AppError> {
    let Some(url) = input.bundle_url.clone() else {
        return Ok((input, None));
    };
    if input.bundle_path.is_some() {
        return Err(AppError::InvalidArgument(
            "bundle_path 和 bundle_url 不能同时提供".into(),
        ));
    }
    let local_archive = registry_archive
        .as_ref()
        .and_then(|archive| archive.local_path);
    let package = registry_archive.as_ref().map(|archive| archive.package);
    let remote_url = local_archive
        .is_none()
        .then(|| registry::validate_package_url(&url))
        .transpose()?;
    let operation_id = input
        .operation_id
        .as_deref()
        .ok_or_else(|| AppError::InvalidArgument("package bundle operation_id 不能为空".into()))?;
    let operation_key = format!("{:x}", Sha256::digest(operation_id.as_bytes()));
    let download_key = match package {
        Some(package) => format!("{operation_key}-{}", package.id),
        None => operation_key.clone(),
    };
    let operation_root = state
        .temp_dir()
        .join("package-bundle-operations")
        .join(&download_key);
    let bundle_root = operation_root.join("bundle");
    let ready_marker = operation_root.join(".ready");
    let source_marker = operation_root.join(".source.json");
    let mut source_identity = serde_json::json!({
        "url": url.trim(),
        "sha256": input.bundle_sha256.as_deref().map(str::trim),
        "signature": package.map(|package| &package.archive_signature),
    });
    if let Some(path) = local_archive {
        source_identity["offline_archive"] = serde_json::to_value(path)?;
    }
    if source_marker.exists() {
        let existing_source: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&source_marker).map_err(AppError::Io)?)
                .map_err(AppError::from)?;
        if existing_source != source_identity {
            return Err(AppError::InvalidArgument(
                "operation_id 已绑定到不同的远程 package bundle".into(),
            ));
        }
    } else {
        std::fs::create_dir_all(&operation_root).map_err(AppError::Io)?;
        std::fs::write(
            &source_marker,
            serde_json::to_vec(&source_identity).map_err(AppError::from)?,
        )
        .map_err(AppError::Io)?;
    }
    if ready_marker.is_file()
        && bundle_root
            .join(a4n_process_catalog::PACKAGE_BUNDLE_MANIFEST_FILE)
            .is_file()
    {
        input.bundle_path = Some(bundle_root.to_string_lossy().into_owned());
        input.bundle_url = None;
        return Ok((input, Some(operation_root)));
    }

    let download_root = state.temp_dir().join("package-bundle-downloads");
    std::fs::create_dir_all(&download_root).map_err(AppError::Io)?;
    let part_path = download_root.join(format!("{download_key}.zip.part"));
    let downloaded = download_root.join(format!("{download_key}.zip"));
    let archive_path = local_archive.unwrap_or(&downloaded);
    let progress_path = download_root.join(format!("{operation_key}.progress.json"));
    let cancel_path = download_root.join(format!("{operation_key}.cancel"));
    if resume {
        match std::fs::remove_file(&cancel_path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(AppError::Io(error)),
        }
    }
    write_download_progress(
        &progress_path,
        operation_id,
        PackageDownloadState::Pending,
        std::fs::metadata(&part_path)
            .map(|metadata| metadata.len())
            .unwrap_or(0),
        None,
        None,
    )?;
    if let Some(remote_url) = remote_url {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(300))
            .redirect(registry::download_redirect_policy())
            .build()
            .map_err(|_| AppError::ConfigError("创建 bundle 下载 Client 失败".into()))?;
        download_bundle_archive(
            &client,
            remote_url,
            &part_path,
            archive_path,
            &progress_path,
            &cancel_path,
            operation_id,
        )
        .await?;
    } else {
        let metadata = std::fs::metadata(archive_path).map_err(AppError::Io)?;
        if !metadata.is_file() || metadata.len() > MAX_REMOTE_BUNDLE_BYTES {
            return Err(AppError::InvalidArgument(
                "离线能力归档无效或超过大小限制".into(),
            ));
        }
    }
    if let Some(expected) = input.bundle_sha256.as_deref() {
        let expected = expected.trim().to_ascii_lowercase();
        let actual = sha256_file(archive_path).map_err(AppError::Io)?;
        if expected.len() != 64 || expected != actual {
            if local_archive.is_none() {
                let _ = std::fs::remove_file(archive_path);
            }
            write_download_progress(
                &progress_path,
                operation_id,
                PackageDownloadState::Failed,
                std::fs::metadata(&part_path)
                    .map(|metadata| metadata.len())
                    .unwrap_or(0),
                None,
                Some("package bundle SHA-256 校验失败"),
            )?;
            return Err(AppError::InvalidState {
                current: "package bundle SHA-256 校验失败".into(),
                operation: "安装 package bundle".into(),
            });
        }
    }
    if let Some(package) = package {
        a4n_process_catalog::verify_capability_archive_signature(
            std::fs::File::open(archive_path).map_err(AppError::Io)?,
            &package.archive_signature,
        )
        .map_err(AppError::ConfigError)?;
    }
    if bundle_root.exists() {
        std::fs::remove_dir_all(&bundle_root).map_err(AppError::Io)?;
    }
    std::fs::create_dir_all(&bundle_root).map_err(AppError::Io)?;
    if let Err(error) = extract_bundle_zip_file(archive_path, &bundle_root) {
        let _ = std::fs::remove_dir_all(&bundle_root);
        return Err(error);
    }
    std::fs::write(&ready_marker, b"ready\n").map_err(AppError::Io)?;
    let archive_size = std::fs::metadata(archive_path).map_err(AppError::Io)?.len();
    write_download_progress(
        &progress_path,
        operation_id,
        PackageDownloadState::Ready,
        archive_size,
        None,
        None,
    )?;
    if local_archive.is_none() {
        std::fs::remove_file(archive_path).map_err(AppError::Io)?;
    }
    let _ = std::fs::remove_file(&cancel_path);
    input.bundle_path = Some(bundle_root.to_string_lossy().into_owned());
    input.bundle_url = None;
    Ok((input, Some(operation_root)))
}

#[cfg(test)]
fn extract_bundle_zip(bytes: &[u8], root: &Path) -> Result<(), AppError> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| AppError::InvalidArgument(format!("package bundle ZIP 无效: {error}")))?;
    extract_zip_archive(&mut archive, root)
}

fn extract_zip_archive<R: std::io::Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    root: &Path,
) -> Result<(), AppError> {
    const MAX_UNPACKED_BYTES: u64 = 2 * 1024 * 1024 * 1024;
    const MAX_BUNDLE_FILES: usize = 50_000;
    if archive.len() > MAX_BUNDLE_FILES {
        return Err(AppError::InvalidArgument(
            "package bundle 文件数量超过限制".into(),
        ));
    }
    let mut seen = std::collections::HashSet::new();
    let mut unpacked_bytes = 0_u64;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|error| {
            AppError::InvalidArgument(format!("读取 package bundle ZIP 条目失败: {error}"))
        })?;
        let name = entry.name().replace('\\', "/");
        let name = name.trim_end_matches('/');
        let relative = Path::new(&name);
        if name.is_empty()
            || name.contains(':')
            || relative.is_absolute()
            || relative.components().any(|component| {
                matches!(
                    component,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
            || name.split('/').any(|part| part.is_empty() || part == ".")
            || !seen.insert(name.to_string())
        {
            return Err(AppError::InvalidArgument(format!(
                "package bundle 路径不安全: {name}"
            )));
        }
        if entry
            .unix_mode()
            .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            return Err(AppError::InvalidArgument(format!(
                "package bundle 禁止符号链接: {name}"
            )));
        }
        unpacked_bytes = unpacked_bytes
            .checked_add(entry.size())
            .filter(|size| *size <= MAX_UNPACKED_BYTES)
            .ok_or_else(|| {
                AppError::InvalidArgument("package bundle 解包体积超过 2 GiB 限制".into())
            })?;
        let destination = root.join(relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&destination).map_err(AppError::Io)?;
            continue;
        }
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent).map_err(AppError::Io)?;
        }
        let mut output = std::fs::File::create(&destination).map_err(AppError::Io)?;
        std::io::copy(&mut entry, &mut output).map_err(AppError::Io)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let permissions = if entry.unix_mode().is_some_and(|mode| mode & 0o111 != 0) {
                0o755
            } else {
                0o644
            };
            output
                .set_permissions(std::fs::Permissions::from_mode(permissions))
                .map_err(AppError::Io)?;
        }
    }
    let manifest = root.join(a4n_process_catalog::PACKAGE_BUNDLE_MANIFEST_FILE);
    if !manifest.is_file() {
        return Err(AppError::InvalidArgument(
            "package bundle 缺少 package-manifest.json".into(),
        ));
    }
    Ok(())
}

async fn download_bundle_archive(
    client: &reqwest::Client,
    url: url::Url,
    part_path: &Path,
    archive_path: &Path,
    progress_path: &Path,
    cancel_path: &Path,
    operation_id: &str,
) -> Result<(), AppError> {
    if archive_path.is_file() {
        if std::fs::metadata(archive_path).map_err(AppError::Io)?.len() <= MAX_REMOTE_BUNDLE_BYTES {
            return Ok(());
        }
        let _ = std::fs::remove_file(archive_path);
    }
    let mut start = std::fs::metadata(part_path)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    if start > MAX_REMOTE_BUNDLE_BYTES {
        let _ = std::fs::remove_file(part_path);
        start = 0;
    }
    if cancel_path.is_file() {
        write_download_progress(
            progress_path,
            operation_id,
            PackageDownloadState::Cancelled,
            start,
            None,
            Some("package bundle 下载已取消"),
        )?;
        return Err(AppError::InvalidState {
            current: "package bundle 下载已取消".into(),
            operation: "下载 package bundle".into(),
        });
    }
    let mut request = client.get(url);
    if start > 0 {
        request = request.header(reqwest::header::RANGE, format!("bytes={start}-"));
    }
    let mut response = request
        .send()
        .await
        .map_err(|_| AppError::ConfigError("下载 package bundle 失败".into()))?;
    if response.status() == reqwest::StatusCode::OK {
        start = 0;
    }
    if !response.status().is_success() {
        return Err(AppError::ConfigError(format!(
            "下载 package bundle 返回 HTTP {}",
            response.status()
        )));
    }
    let range_total = validate_download_response(&response, start)?;
    if response
        .content_length()
        .is_some_and(|length| length > MAX_REMOTE_BUNDLE_BYTES.saturating_sub(start))
    {
        return Err(AppError::InvalidArgument(
            "package bundle 超过 512 MiB 限制".into(),
        ));
    }
    let total = range_total.or_else(|| {
        response
            .content_length()
            .and_then(|length| start.checked_add(length))
    });
    write_download_progress(
        progress_path,
        operation_id,
        PackageDownloadState::Downloading,
        start,
        total,
        None,
    )?;
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .append(start > 0)
        .truncate(start == 0)
        .open(part_path)
        .map_err(AppError::Io)?;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| AppError::ConfigError("读取 package bundle 下载内容失败".into()))?
    {
        if cancel_path.is_file() {
            write_download_progress(
                progress_path,
                operation_id,
                PackageDownloadState::Cancelled,
                file.stream_position().map_err(AppError::Io)?,
                total,
                Some("package bundle 下载已取消"),
            )?;
            return Err(AppError::InvalidState {
                current: "package bundle 下载已取消".into(),
                operation: "下载 package bundle".into(),
            });
        }
        let position = file.stream_position().map_err(AppError::Io)?;
        if chunk.len() as u64 > MAX_REMOTE_BUNDLE_BYTES.saturating_sub(position) {
            return Err(AppError::InvalidArgument(
                "package bundle 超过 512 MiB 限制".into(),
            ));
        }
        file.write_all(&chunk).map_err(AppError::Io)?;
        let size = file.stream_position().map_err(AppError::Io)?;
        write_download_progress(
            progress_path,
            operation_id,
            PackageDownloadState::Downloading,
            size,
            total,
            None,
        )?;
    }
    let received = file.stream_position().map_err(AppError::Io)?;
    if total.is_some_and(|total| total != received) {
        return Err(AppError::InvalidArgument(
            "package bundle 下载长度与响应不一致".into(),
        ));
    }
    file.flush().map_err(AppError::Io)?;
    drop(file);
    write_download_progress(
        progress_path,
        operation_id,
        PackageDownloadState::Ready,
        std::fs::metadata(part_path).map_err(AppError::Io)?.len(),
        total,
        None,
    )?;
    std::fs::rename(part_path, archive_path).map_err(AppError::Io)
}

fn validate_download_response(
    response: &reqwest::Response,
    start: u64,
) -> Result<Option<u64>, AppError> {
    if response.status() == reqwest::StatusCode::OK && start == 0 {
        return Ok(None);
    }
    if response.status() != reqwest::StatusCode::PARTIAL_CONTENT {
        return Err(AppError::InvalidArgument(
            "package bundle 下载响应状态无效".into(),
        ));
    }
    let invalid_range = || AppError::InvalidArgument("package bundle Content-Range 无效".into());
    let range = response
        .headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|header| header.to_str().ok())
        .and_then(|value| value.strip_prefix("bytes "))
        .ok_or_else(invalid_range)?;
    let (interval, total) = range.split_once('/').ok_or_else(invalid_range)?;
    let (first, last) = interval.split_once('-').ok_or_else(invalid_range)?;
    let first = first.parse::<u64>().map_err(|_| invalid_range())?;
    let last = last.parse::<u64>().map_err(|_| invalid_range())?;
    let total = total.parse::<u64>().map_err(|_| invalid_range())?;
    if first != start
        || first > last
        || last.checked_add(1) != Some(total)
        || total > MAX_REMOTE_BUNDLE_BYTES
        || response
            .content_length()
            .is_some_and(|length| length != total - start)
    {
        return Err(invalid_range());
    }
    Ok(Some(total))
}

fn write_download_progress(
    path: &Path,
    operation_id: &str,
    state: PackageDownloadState,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
    error: Option<&str>,
) -> Result<(), AppError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(AppError::Io)?;
    }
    let progress = PackageDownloadProgressSummary {
        operation_id: operation_id.to_string(),
        state,
        downloaded_bytes,
        total_bytes,
        error: error.map(str::to_string),
    };
    let pending = path.with_extension("tmp");
    std::fs::write(
        &pending,
        serde_json::to_vec(&progress).map_err(AppError::from)?,
    )
    .map_err(AppError::Io)?;
    std::fs::rename(pending, path).map_err(AppError::Io)
}

fn extract_bundle_zip_file(archive_path: &Path, root: &Path) -> Result<(), AppError> {
    let file = std::fs::File::open(archive_path).map_err(AppError::Io)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|error| AppError::InvalidArgument(format!("package bundle ZIP 无效: {error}")))?;
    extract_zip_archive(&mut archive, root)
}

fn sha256_file(path: &Path) -> Result<String, std::io::Error> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 1024 * 1024];
    loop {
        let read = std::io::Read::read(&mut file, &mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub async fn remove_package_bundle(
    state: &AppState,
    user_id: i64,
    input: RemovePackageBundleInput,
) -> Result<PackageBundleRemoveSummary, AppError> {
    let _installation = BUNDLE_INSTALLATION.lock().await;
    let _lifecycle = state.package_lifecycle.lock().await;
    state
        .package_mutation_application()
        .remove_bundle(user_id, input)
        .await
}

pub async fn rollback_package_bundle(
    state: &AppState,
    user_id: i64,
    input: RollbackPackageBundleInput,
) -> Result<PackageBundleRollbackSummary, AppError> {
    let _installation = BUNDLE_INSTALLATION.lock().await;
    let _lifecycle = state.package_lifecycle.lock().await;
    state
        .package_mutation_application()
        .rollback_bundle(user_id, input)
        .await
}

async fn start_package_processes(state: &AppState, package_id: PackageId) -> Result<(), AppError> {
    let processes = state.package_read_application().owned_processes(package_id);
    state
        .start_managed_sidecars_for_services(&processes.services)
        .await
        .map_err(|error| AppError::InvalidState {
            current: error,
            operation: format!("启动功能包 {} 的 managed service", package_id.as_str()),
        })?;
    state
        .package_workers()
        .start(&processes.workers)
        .await
        .map_err(AppError::ConfigError)
}

fn package_startup_order(mut packages: Vec<PackageDefinition>) -> Result<Vec<PackageId>, AppError> {
    let mut ordered = Vec::with_capacity(packages.len());
    while !packages.is_empty() {
        let index = packages
            .iter()
            .position(|package| {
                // For managed storage, RAG may need the local package's admission on restart.
                (package.id != PackageId::VectorRag
                    || !packages
                        .iter()
                        .any(|pending| pending.id == PackageId::QdrantLocal))
                    && package
                        .dependencies
                        .iter()
                        .all(|dependency| ordered.contains(dependency))
            })
            .ok_or_else(|| AppError::ConfigError("功能包依赖缺失或存在循环".into()))?;
        ordered.push(packages.remove(index).id);
    }
    Ok(ordered)
}

pub(crate) async fn start_required_package_processes(state: &AppState) -> Result<(), AppError> {
    let overview = state.package_read_application().overview().await?;
    for package_id in package_startup_order(a4n_api_contract::package::package_catalog().packages)?
    {
        let package = overview
            .iter()
            .find(|package| package.package_id == package_id)
            .ok_or_else(|| {
                AppError::ConfigError(format!("缺少功能包 {} 的状态", package_id.as_str()))
            })?;
        if !package.required {
            continue;
        }
        if package.installation != PackageInstallationState::Installed
            || package.host_state != PackageHostState::Enabled
        {
            return Err(AppError::ConfigError(format!(
                "核心功能包 {} 未安装或未启用",
                package_id.as_str()
            )));
        }
        if !state
            .package_read_application()
            .execution_enabled(package_id)
            .await?
        {
            return Err(AppError::ConfigError(format!(
                "核心功能包 {} 的依赖未能启动",
                package_id.as_str()
            )));
        }
        start_package_processes(state, package_id).await?;
    }
    Ok(())
}

async fn progress_package_lifecycle(
    state: &AppState,
    operation_id: &str,
    package_id: PackageId,
    action: PackageLifecycleAction,
) -> Result<(), AppError> {
    if matches!(
        action,
        PackageLifecycleAction::Install
            | PackageLifecycleAction::Remove
            | PackageLifecycleAction::Update
            | PackageLifecycleAction::Rollback
    ) {
        // A live download or file switch still owns the durable operation.
        // Reconcile only after its caller releases the installation lock.
        let Ok(_installation) = BUNDLE_INSTALLATION.try_lock() else {
            return Ok(());
        };
        let operation = state
            .package_mutation_application()
            .advance_lifecycle(operation_id)
            .await?;
        if matches!(
            operation.state,
            PackageLifecycleState::Completed | PackageLifecycleState::Failed
        ) {
            cleanup_package_operation_source(state, operation_id);
        }
        return Ok(());
    }
    if action == PackageLifecycleAction::Enable {
        let definition = a4n_api_contract::package::package_catalog()
            .packages
            .into_iter()
            .find(|definition| definition.id == package_id)
            .ok_or_else(|| AppError::ConfigError("功能包不在 catalog 中".into()))?;
        for dependency in definition.dependencies {
            if !state
                .package_read_application()
                .execution_enabled(dependency)
                .await?
            {
                return Err(AppError::ConfigError(format!(
                    "功能包 {} 的依赖 {} 尚未就绪",
                    package_id.as_str(),
                    dependency.as_str()
                )));
            }
        }
        let failure = match start_package_processes(state, package_id).await {
            Ok(())
                if state.package_read_application().health(package_id).await
                    == PackageHealth::Healthy =>
            {
                None
            }
            Ok(()) => Some("功能包依赖服务当前不可用".to_string()),
            Err(error) => Some(error.to_string()),
        };
        if let Some(error) = failure {
            state
                .package_workers()
                .ensure_host_running()
                .map_err(AppError::ConfigError)?;
            stop_package_processes(state, package_id)
                .await
                .map_err(|cleanup| {
                    AppError::ConfigError(format!("{error}，清理启动进程失败: {cleanup}"))
                })?;
            state
                .package_mutation_application()
                .fail_enable(operation_id, &error)
                .await?;
            return Ok(());
        }
    } else if state
        .package_read_application()
        .has_workload(package_id)
        .await?
    {
        // A disabling package is not included in the startup enabled-service
        // set. Keep its provider/worker service alive while durable workload
        // or cleanup/reconcile facts still require it, including after a
        // restart.
        start_package_processes(state, package_id).await?;
    }

    let operation = state
        .package_mutation_application()
        .advance_lifecycle(operation_id)
        .await?;
    if action != PackageLifecycleAction::Disable
        || matches!(
            operation.state,
            PackageLifecycleState::Completed | PackageLifecycleState::Failed
        )
    {
        return Ok(());
    }
    if operation.state != PackageLifecycleState::Draining {
        return Ok(());
    }

    if state
        .package_read_application()
        .has_workload(package_id)
        .await?
        || state.package_workers().has_active_calls(
            &state
                .package_read_application()
                .owned_processes(package_id)
                .workers,
        )?
    {
        return Ok(());
    }
    stop_package_processes(state, package_id).await?;
    state
        .package_mutation_application()
        .finalize_disable(operation_id)
        .await?;
    Ok(())
}

async fn stop_package_processes(state: &AppState, package_id: PackageId) -> Result<(), AppError> {
    let processes = state
        .package_read_application()
        .processes_safe_to_stop(package_id)
        .await?;
    let workers = state.package_workers().stop(&processes.workers).await;
    let services = state
        .stop_managed_sidecars_for_services(&processes.services)
        .await;
    let errors = workers
        .err()
        .into_iter()
        .chain(services.err())
        .collect::<Vec<_>>();
    if !errors.is_empty() {
        return Err(AppError::InvalidState {
            current: errors.join("; "),
            operation: format!("停止功能包 {} 的 managed service", package_id.as_str()),
        });
    }
    Ok(())
}

fn cleanup_package_operation_source(state: &AppState, operation_id: &str) {
    let key = format!("{:x}", Sha256::digest(operation_id.as_bytes()));
    let root = state.temp_dir().join("package-bundle-operations").join(key);
    if let Err(error) = std::fs::remove_dir_all(&root)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(path = %root.display(), error = %error, "清理 package bundle operation 源目录失败");
    }
}

pub async fn get_package_operation(
    state: &AppState,
    user_id: i64,
    input: GetPackageOperationInput,
) -> Result<PackageLifecycleSummary, AppError> {
    state
        .package_read_application()
        .operation(user_id, input)
        .await
}

pub async fn get_package_download_progress(
    state: &AppState,
    user_id: i64,
    input: GetPackageDownloadProgressInput,
) -> Result<PackageDownloadProgressSummary, AppError> {
    state
        .package_read_application()
        .download_progress(user_id, input)
        .await
}

pub async fn cancel_package_download(
    state: &AppState,
    user_id: i64,
    input: a4n_api_contract::package::CancelPackageDownloadInput,
) -> Result<PackageDownloadProgressSummary, AppError> {
    state
        .package_mutation_application()
        .cancel_download(user_id, input)
        .await
}

pub async fn get_package_preferences(
    state: &AppState,
    user_id: i64,
) -> Result<PackagePreferencesSummary, AppError> {
    state.package_read_application().preferences(user_id).await
}

pub async fn update_package_preferences(
    state: &AppState,
    user_id: i64,
    input: UpdatePackagePreferencesInput,
) -> Result<PackagePreferencesSummary, AppError> {
    state
        .package_mutation_application()
        .update_preferences(user_id, input)
        .await
}

/// 进程启动后持续接续未终态的 Host package operation。操作事实仍在 DB，
/// worker 只负责重新调用 orchestrator owner，不缓存第二份状态。
pub(crate) fn spawn_package_lifecycle_worker(state: AppState) {
    tokio::spawn(async move {
        loop {
            if state.package_workers().ensure_host_running().is_err() {
                return;
            }
            if let Err(error) = recover_package_lifecycles(&state).await {
                tracing::warn!(error = %error, "读取未完成功能包生命周期操作失败");
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
}

pub(crate) async fn recover_package_lifecycles(state: &AppState) -> Result<(), AppError> {
    let _lifecycle = state.package_lifecycle.lock().await;
    let mut operations = state
        .package_read_application()
        .pending_lifecycle_operations()
        .await?;
    let ordered = package_startup_order(a4n_api_contract::package::package_catalog().packages)?;
    let mut failed = Vec::new();
    operations.sort_by_key(|operation| {
        ordered
            .iter()
            .position(|id| id.as_str() == operation.package_id)
            .unwrap_or(ordered.len())
    });
    for operation in operations {
        state
            .package_workers()
            .ensure_host_running()
            .map_err(AppError::ConfigError)?;
        let _agent_admission = if operation.package_id == PackageId::Agent.as_str() {
            Some(state.lock_agent_admission().await)
        } else {
            None
        };
        let Some(package_id) = PackageId::parse(&operation.package_id) else {
            return Err(AppError::ConfigError(format!(
                "功能包操作 {} 包含未知 package id",
                operation.operation_id
            )));
        };
        let action = match operation.action.as_str() {
            "enable" => PackageLifecycleAction::Enable,
            "disable" => PackageLifecycleAction::Disable,
            "install" => PackageLifecycleAction::Install,
            "remove" => PackageLifecycleAction::Remove,
            "update" => PackageLifecycleAction::Update,
            "rollback" => PackageLifecycleAction::Rollback,
            _ => {
                return Err(AppError::ConfigError(format!(
                    "功能包操作 {} 包含未知 action",
                    operation.operation_id
                )));
            }
        };
        if let Err(error) =
            progress_package_lifecycle(state, &operation.operation_id, package_id, action).await
        {
            state
                .package_workers()
                .ensure_host_running()
                .map_err(AppError::ConfigError)?;
            if action == PackageLifecycleAction::Enable && operation.requested_by_user_id.is_none()
            {
                state
                    .package_mutation_application()
                    .record_startup_failure(package_id, error.to_string())
                    .await?;
                failed.push((package_id, error.to_string()));
                // A shared process is stopped only after dependent admission has closed.
                continue;
            }
            tracing::warn!(operation_id = %operation.operation_id, error = %error,
                "接续功能包生命周期操作失败，保留非终态操作以便重试");
        }
    }
    let mut cleanup_errors = Vec::new();
    for (package_id, startup_error) in failed {
        if let Err(cleanup) = stop_package_processes(state, package_id).await {
            let error = format!("{startup_error}; 清理启动进程失败: {cleanup}");
            state
                .package_mutation_application()
                .record_startup_failure(package_id, error.clone())
                .await
                .map_err(|record| {
                    AppError::Internal(anyhow::anyhow!("{error}; 保存清理失败状态失败: {record}"))
                })?;
            cleanup_errors.push(error);
        }
    }
    if cleanup_errors.is_empty() {
        Ok(())
    } else {
        Err(AppError::ConfigError(cleanup_errors.join("; ")))
    }
}

pub(crate) async fn package_execution_enabled(
    state: &AppState,
    package_id: PackageId,
) -> Result<bool, AppError> {
    state
        .package_read_application()
        .execution_enabled(package_id)
        .await
}

pub(crate) async fn ensure_package_execution_enabled(
    state: &AppState,
    package_id: PackageId,
) -> Result<(), AppError> {
    state
        .package_mutation_application()
        .ensure_execution_enabled(package_id)
        .await
}

#[cfg(test)]
mod tests {
    use super::{
        PackageDownloadProgressSummary, PackageDownloadState, download_bundle_archive,
        extract_bundle_zip,
    };
    use std::io::{Cursor, Write};

    #[test]
    fn startup_resolves_dependencies_before_consumers_regardless_of_catalog_order() {
        let mut packages = a4n_api_contract::package::package_catalog().packages;
        packages.reverse();
        let ordered = super::package_startup_order(packages.clone()).unwrap();
        let local = ordered
            .iter()
            .position(|id| *id == a4n_api_contract::package::PackageId::QdrantLocal)
            .unwrap();
        let rag = ordered
            .iter()
            .position(|id| *id == a4n_api_contract::package::PackageId::VectorRag)
            .unwrap();
        assert!(local < rag);
        for package in &packages {
            let position = ordered.iter().position(|id| *id == package.id).unwrap();
            for dependency in &package.dependencies {
                assert!(ordered.iter().position(|id| id == dependency).unwrap() < position);
            }
        }
        let cyclic_id = packages[0].id;
        packages[0].dependencies.push(cyclic_id);
        assert!(super::package_startup_order(packages).is_err());
    }

    #[test]
    fn download_progress_readers_never_observe_partial_json() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("progress.json");
        super::write_download_progress(
            &path,
            "atomic-progress",
            PackageDownloadState::Downloading,
            0,
            Some(100),
            None,
        )
        .unwrap();
        let completed = Arc::new(AtomicBool::new(false));
        std::thread::scope(|scope| {
            let reader_done = completed.clone();
            let reader_path = &path;
            scope.spawn(move || {
                while !reader_done.load(Ordering::Acquire) {
                    let bytes = std::fs::read(reader_path).unwrap();
                    let progress: PackageDownloadProgressSummary =
                        serde_json::from_slice(&bytes).unwrap();
                    assert_eq!(progress.operation_id, "atomic-progress");
                }
            });
            for downloaded in 1..=100 {
                super::write_download_progress(
                    &path,
                    "atomic-progress",
                    PackageDownloadState::Downloading,
                    downloaded,
                    Some(100),
                    None,
                )
                .unwrap();
            }
            completed.store(true, Ordering::Release);
        });
    }

    #[test]
    fn remote_bundle_zip_rejects_path_traversal() {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .start_file("../outside", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"bad").unwrap();
        let bytes = writer.finish().unwrap().into_inner();
        let root = tempfile::tempdir().unwrap();
        assert!(extract_bundle_zip(&bytes, root.path()).is_err());
    }

    #[test]
    fn bundle_zip_accepts_directories_and_preserves_executable_permissions() {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .add_directory("bin/", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer
            .start_file(
                "bin/worker",
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Zstd)
                    .unix_permissions(0o755),
            )
            .unwrap();
        writer.write_all(b"worker").unwrap();
        writer
            .start_file(
                "package-manifest.json",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        writer.write_all(b"{}").unwrap();
        let bytes = writer.finish().unwrap().into_inner();
        let root = tempfile::tempdir().unwrap();
        extract_bundle_zip(&bytes, root.path()).unwrap();
        assert_eq!(
            std::fs::read(root.path().join("bin/worker")).unwrap(),
            b"worker"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(root.path().join("bin/worker"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o755
            );
        }
    }

    #[tokio::test]
    async fn remote_bundle_resume_rejects_wrong_range_without_corrupting_partial_file() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 2048];
            stream.read(&mut request).unwrap();
            stream.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Length: 3\r\nContent-Range: bytes 3-5/6\r\nConnection: close\r\n\r\nbad").unwrap();
        });
        let root = tempfile::tempdir().unwrap();
        let part = root.path().join("bundle.part");
        let archive = root.path().join("bundle.zip");
        std::fs::write(&part, b"good").unwrap();
        let result = download_bundle_archive(
            &reqwest::Client::builder().no_proxy().build().unwrap(),
            url::Url::parse(&format!("http://{address}/bundle.zip?token=private")).unwrap(),
            &part,
            &archive,
            &root.path().join("progress.json"),
            &root.path().join("cancel"),
            "wrong-range",
        )
        .await;
        server.join().unwrap();
        assert!(result.unwrap_err().to_string().contains("Content-Range"));
        assert_eq!(std::fs::read(&part).unwrap(), b"good");
        assert!(!archive.exists());
    }

    #[tokio::test]
    async fn remote_bundle_accepts_full_response_to_range_without_requesting_twice() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 2048];
            stream.read(&mut request).unwrap();
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\npackage",
                )
                .unwrap();
        });
        let root = tempfile::tempdir().unwrap();
        let part = root.path().join("bundle.part");
        let archive = root.path().join("bundle.zip");
        std::fs::write(&part, b"partial").unwrap();
        download_bundle_archive(
            &reqwest::Client::builder().no_proxy().build().unwrap(),
            url::Url::parse(&format!("http://{address}/bundle.zip")).unwrap(),
            &part,
            &archive,
            &root.path().join("progress.json"),
            &root.path().join("cancel"),
            "full-response",
        )
        .await
        .unwrap();
        server.join().unwrap();
        assert_eq!(std::fs::read(archive).unwrap(), b"package");
    }

    #[tokio::test]
    async fn remote_bundle_download_resumes_partial_file() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let payload = b"package bundle payload".to_vec();
        let split = 8;
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let remaining = payload[split..].to_vec();
        let payload_len = payload.len();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 2048];
            let size = stream.read(&mut request).unwrap();
            let request = String::from_utf8_lossy(&request[..size]);
            assert!(
                request
                    .to_ascii_lowercase()
                    .contains(&format!("range: bytes={split}-"))
            );
            write!(
                stream,
                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
                remaining.len(),
                split,
                payload_len - 1,
                payload_len
            )
            .unwrap();
            stream.write_all(&remaining).unwrap();
        });
        let temp = tempfile::tempdir().unwrap();
        let part = temp.path().join("bundle.part");
        let archive = temp.path().join("bundle.zip");
        let progress = temp.path().join("progress.json");
        let cancel = temp.path().join("cancel");
        std::fs::write(&part, &payload[..split]).unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        download_bundle_archive(
            &client,
            url::Url::parse(&format!("http://{address}/bundle.zip")).unwrap(),
            &part,
            &archive,
            &progress,
            &cancel,
            "operation-test",
        )
        .await
        .unwrap();
        server.join().unwrap();
        assert_eq!(std::fs::read(archive).unwrap(), payload);
        let progress: PackageDownloadProgressSummary =
            serde_json::from_slice(&std::fs::read(progress).unwrap()).unwrap();
        assert_eq!(progress.state, PackageDownloadState::Ready);
        assert_eq!(progress.downloaded_bytes, payload.len() as u64);
    }

    #[tokio::test]
    async fn remote_bundle_download_honors_cancel_marker_before_request() {
        let temp = tempfile::tempdir().unwrap();
        let part = temp.path().join("bundle.part");
        let archive = temp.path().join("bundle.zip");
        let progress = temp.path().join("progress.json");
        let cancel = temp.path().join("cancel");
        std::fs::write(&cancel, b"cancel\n").unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let error = download_bundle_archive(
            &client,
            url::Url::parse("http://127.0.0.1:1/bundle.zip").unwrap(),
            &part,
            &archive,
            &progress,
            &cancel,
            "operation-cancel",
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("取消"));
        let progress: PackageDownloadProgressSummary =
            serde_json::from_slice(&std::fs::read(progress).unwrap()).unwrap();
        assert_eq!(progress.state, PackageDownloadState::Cancelled);
    }
}
