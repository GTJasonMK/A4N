use a4n_api_contract::command_manifest::{API_COMMANDS, CommandAdmission, command_admission};
use a4n_api_contract::package::{
    GetPackageDownloadProgressInput, InstallPackageBundleInput, PackageBundleInstallSummary,
    PackageBundleRemoveSummary, PackageBundleRollbackSummary, PackageCommandAvailability,
    PackageCommandCategory, PackageDefinition, PackageDownloadProgressSummary,
    PackageDownloadState, PackageHealth, PackageHostState, PackageId, PackageInstallationState,
    PackageLifecycleAction, PackageLifecycleState, PackageLifecycleSummary, PackageOverview,
    PackagePreferencesSummary, PackageProcesses, PackageReasonCode, RemovePackageBundleInput,
    RollbackPackageBundleInput, StartPackageLifecycleInput, UpdatePackagePreferencesInput,
    package_catalog,
};
use a4n_domain::package::HostPackageOperationRecord;
use a4n_error::AppError;
use a4n_service_protocol::HealthStatus;
use sha2::Digest;

use super::OrchestratorContext;
use crate::admin::AdminPermission;

mod mutations;

impl OrchestratorContext {
    fn package_download_path(&self, operation_id: &str, suffix: &str) -> std::path::PathBuf {
        let key = format!("{:x}", sha2::Sha256::digest(operation_id.as_bytes()));
        self.temp_dir()
            .join("package-bundle-downloads")
            .join(format!("{key}.{suffix}"))
    }

    pub(crate) async fn package_download_progress(
        &self,
        user_id: i64,
        input: GetPackageDownloadProgressInput,
    ) -> Result<PackageDownloadProgressSummary, AppError> {
        self.require_admin_permission(user_id, AdminPermission::ManageSettings)
            .await?;
        let path = self.package_download_path(&input.operation_id, "progress.json");
        if !path.is_file() {
            return Ok(PackageDownloadProgressSummary {
                operation_id: input.operation_id,
                state: PackageDownloadState::Pending,
                downloaded_bytes: 0,
                total_bytes: None,
                error: None,
            });
        }
        serde_json::from_slice(&std::fs::read(path).map_err(AppError::Io)?).map_err(|error| {
            AppError::InvalidState {
                current: format!("解析 package 下载进度失败: {error}"),
                operation: "读取 package 下载进度".to_string(),
            }
        })
    }

    pub(crate) async fn cancel_package_download(
        &self,
        user_id: i64,
        input: a4n_api_contract::package::CancelPackageDownloadInput,
    ) -> Result<PackageDownloadProgressSummary, AppError> {
        self.require_admin_permission(user_id, AdminPermission::ManageSettings)
            .await?;
        let marker = self.package_download_path(&input.operation_id, "cancel");
        if let Some(parent) = marker.parent() {
            std::fs::create_dir_all(parent).map_err(AppError::Io)?;
        }
        std::fs::write(marker, b"cancel\n").map_err(AppError::Io)?;
        self.package_download_progress(
            user_id,
            GetPackageDownloadProgressInput {
                operation_id: input.operation_id,
            },
        )
        .await
    }

    pub(crate) async fn package_overview(&self) -> Result<Vec<PackageOverview>, AppError> {
        let states = a4n_db::package::list_host_package_states(self.database.executor()).await?;
        let mut overview = Vec::new();
        for definition in package_catalog().packages {
            let state = states
                .iter()
                .find(|state| state.package_id == definition.id.as_str());
            let lifecycle = match state {
                Some(state) => a4n_db::package::latest_package_operation(
                    self.database.executor(),
                    &state.package_id,
                )
                .await?
                .map(package_lifecycle_summary)
                .transpose()?,
                None => None,
            };
            let (installation, host_state, status_version) = match state {
                Some(state) => (
                    installation_state(&state.installation_state),
                    host_state(&state.host_state)?,
                    parse_status_version(state.status_version, "读取功能包状态")?,
                ),
                None => (
                    PackageInstallationState::Unknown,
                    PackageHostState::Disabled,
                    0,
                ),
            };
            overview.push(PackageOverview {
                package_id: definition.id,
                required: definition.required,
                installation,
                installed_version: state.and_then(|state| state.installed_version.clone()),
                host_state,
                health: if lifecycle.as_ref().is_some_and(|operation| {
                    operation.action == PackageLifecycleAction::Enable
                        && operation.state == PackageLifecycleState::Failed
                }) {
                    PackageHealth::Unhealthy
                } else {
                    self.package_health(definition.id).await
                },
                status_version,
                lifecycle,
            });
        }
        Ok(overview)
    }

    pub(crate) async fn package_command_availability(
        &self,
        user_id: i64,
        command: &str,
    ) -> Result<PackageCommandAvailability, AppError> {
        let admission = command_admission(command)
            .ok_or_else(|| AppError::NotFound(format!("未知 Host API 命令: {command}")))?;
        self.package_command_availability_for(user_id, command.to_owned(), admission)
            .await
    }

    pub(crate) async fn list_package_command_availability(
        &self,
        user_id: i64,
        commands: Option<&[String]>,
    ) -> Result<Vec<PackageCommandAvailability>, AppError> {
        let command_names = commands
            .map(|commands| commands.to_vec())
            .unwrap_or_else(|| {
                API_COMMANDS
                    .iter()
                    .map(|command| (*command).to_string())
                    .collect()
            });
        let mut result = Vec::with_capacity(command_names.len());
        for command in command_names {
            let Some(admission) = command_admission(&command) else {
                result.push(PackageCommandAvailability {
                    command,
                    package_id: PackageId::Platform,
                    category: PackageCommandCategory::Normal,
                    available: false,
                    reason_code: PackageReasonCode::UnknownCommand,
                    status_version: 0,
                });
                continue;
            };
            result.push(
                self.package_command_availability_for(user_id, command, admission)
                    .await?,
            );
        }
        Ok(result)
    }

    pub(crate) async fn package_execution_enabled(
        &self,
        package_id: PackageId,
    ) -> Result<bool, AppError> {
        Ok(self
            .package_execution_block_reason(package_id)
            .await?
            .is_none())
    }

    pub(crate) async fn ensure_package_execution_enabled(
        &self,
        package_id: PackageId,
    ) -> Result<(), AppError> {
        if let Some(reason_code) = self.package_execution_block_reason(package_id).await? {
            return Err(package_lifecycle_error(
                package_id,
                reason_code,
                "功能包执行准入已关闭",
            ));
        }
        Ok(())
    }

    async fn package_execution_block_reason(
        &self,
        package_id: PackageId,
    ) -> Result<Option<PackageReasonCode>, AppError> {
        let Some(state) =
            a4n_db::package::host_package_state(self.database.executor(), package_id.as_str())
                .await?
        else {
            return Ok(Some(PackageReasonCode::NotInstalled));
        };
        if let Some(operation) =
            a4n_db::package::latest_package_operation(self.database.executor(), package_id.as_str())
                .await?
        {
            let artifact_operation = matches!(
                operation.action.as_str(),
                a4n_db::package::ACTION_INSTALL
                    | a4n_db::package::ACTION_REMOVE
                    | a4n_db::package::ACTION_UPDATE
                    | a4n_db::package::ACTION_ROLLBACK
            );
            let operation_pending = matches!(
                operation.state.as_str(),
                a4n_db::package::OPERATION_PENDING
                    | a4n_db::package::OPERATION_DRAINING
                    | a4n_db::package::OPERATION_WAITING_EXTERNAL
            );
            if artifact_operation && operation_pending {
                return Ok(Some(PackageReasonCode::OperationInProgress));
            }
        }
        if installation_state(&state.installation_state) != PackageInstallationState::Installed {
            return Ok(Some(match installation_state(&state.installation_state) {
                PackageInstallationState::Incompatible => PackageReasonCode::Incompatible,
                PackageInstallationState::Missing | PackageInstallationState::Unknown => {
                    PackageReasonCode::NotInstalled
                }
                PackageInstallationState::Installed => unreachable!(),
            }));
        }
        Ok(match host_state(&state.host_state)? {
            PackageHostState::Enabled => {
                if self.dependencies_available(package_id).await? {
                    None
                } else {
                    Some(PackageReasonCode::CapabilityUnavailable)
                }
            }
            PackageHostState::Disabled => Some(PackageReasonCode::Disabled),
            PackageHostState::Disabling => Some(PackageReasonCode::Disabling),
            PackageHostState::Enabling => Some(PackageReasonCode::OperationInProgress),
        })
    }

    pub(crate) async fn pending_package_lifecycle_operations(
        &self,
    ) -> Result<Vec<HostPackageOperationRecord>, AppError> {
        a4n_db::package::pending_package_operations(self.database.executor()).await
    }

    pub(crate) async fn install_package_bundle(
        &self,
        user_id: i64,
        input: InstallPackageBundleInput,
    ) -> Result<PackageBundleInstallSummary, AppError> {
        self.require_admin_permission(user_id, AdminPermission::ManageSettings)
            .await?;
        if input.bundle_url.is_some() {
            return Err(AppError::InvalidState {
                current: "bundle_url 必须先由 Runtime 下载并解包".into(),
                operation: "安装 package bundle".into(),
            });
        }
        let bundle_path = input.bundle_path.as_deref().unwrap_or_default().trim();
        if bundle_path.is_empty() {
            return Err(AppError::InvalidArgument("bundle_path 不能为空".into()));
        }
        let path = std::path::Path::new(bundle_path);
        if !path.is_absolute() {
            return Err(AppError::InvalidArgument(
                "bundle_path 必须是绝对路径".into(),
            ));
        }
        let manifest_path = path.join(a4n_process_catalog::PACKAGE_BUNDLE_MANIFEST_FILE);
        let manifest_bytes = std::fs::read(&manifest_path).map_err(AppError::Io)?;
        let manifest: a4n_process_catalog::PackageBundleManifest =
            serde_json::from_slice(&manifest_bytes).map_err(|error| {
                AppError::InvalidArgument(format!("解析 package bundle manifest 失败: {error}"))
            })?;
        if manifest
            .package_ids
            .iter()
            .filter_map(|id| PackageId::parse(id))
            .any(PackageId::is_required)
        {
            return Err(AppError::InvalidArgument(
                "基础功能包由核心应用更新，能力安装包不得覆盖基础功能包".into(),
            ));
        }
        let operation_package = manifest
            .package_ids
            .iter()
            .find_map(|id| PackageId::parse(id).filter(|package| !package.is_required()))
            .or_else(|| {
                manifest
                    .package_ids
                    .iter()
                    .find_map(|id| PackageId::parse(id))
            })
            .ok_or_else(|| {
                AppError::InvalidArgument("package bundle 没有已知 package id".into())
            })?;
        let store = a4n_process_catalog::PackageStore::new(self.data_dir());
        let manifest_sha256 = format!("{:x}", sha2::Sha256::digest(&manifest_bytes));
        let is_update = store
            .load_lock()
            .map_err(AppError::ConfigError)?
            .is_some_and(|lock| {
                lock.packages.iter().any(|entry| {
                    entry.id == operation_package.as_str()
                        && entry.manifest_sha256 != manifest_sha256
                })
            });
        let action = if is_update {
            a4n_db::package::ACTION_UPDATE
        } else {
            a4n_db::package::ACTION_INSTALL
        };
        let operation_id = input
            .operation_id
            .clone()
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let operation = a4n_db::package::start_package_artifact_operation(
            self.database.executor(),
            &operation_id,
            operation_package.as_str(),
            action,
            Some((&manifest.version, &manifest_sha256)),
            Some(user_id),
        )
        .await?;
        if operation.state == a4n_db::package::OPERATION_FAILED {
            return Err(AppError::InvalidState {
                current: operation
                    .error
                    .unwrap_or_else(|| "功能包文件操作已失败".to_string()),
                operation: "重试功能包文件操作".to_string(),
            });
        }
        if operation.state != a4n_db::package::OPERATION_COMPLETED {
            if let Err(error) = store.install_signed_bundle(path, &manifest_sha256) {
                a4n_db::package::finish_package_artifact_operation(
                    self.database.executor(),
                    &operation_id,
                    operation.status_version,
                    a4n_db::package::OPERATION_FAILED,
                    Some(PackageReasonCode::CapabilityUnavailable.as_str()),
                    Some(&error),
                )
                .await?;
                return Err(AppError::ConfigError(error));
            }
            self.initialize_package_states().await?;
            a4n_db::package::finish_package_artifact_operation(
                self.database.executor(),
                &operation_id,
                operation.status_version,
                a4n_db::package::OPERATION_COMPLETED,
                None,
                None,
            )
            .await?;
        }
        let version = manifest.version;
        let mut packages = manifest
            .package_ids
            .iter()
            .filter_map(|id| PackageId::parse(id))
            .collect::<Vec<_>>();
        packages.sort_by_key(|package| package.as_str());
        Ok(PackageBundleInstallSummary {
            operation_id,
            packages,
            version,
        })
    }

    pub(crate) async fn remove_package_bundle(
        &self,
        user_id: i64,
        input: RemovePackageBundleInput,
    ) -> Result<PackageBundleRemoveSummary, AppError> {
        self.require_admin_permission(user_id, AdminPermission::ManageSettings)
            .await?;
        if let Some(operation_id) = input.operation_id.as_deref()
            && let Some(operation) =
                a4n_db::package::package_operation(self.database.executor(), operation_id).await?
        {
            if operation.package_id != input.package_id.as_str()
                || operation.action != a4n_db::package::ACTION_REMOVE
            {
                return Err(AppError::InvalidArgument(
                    "operation_id 已绑定到不同的功能包移除请求".to_string(),
                ));
            }
            if operation.state == a4n_db::package::OPERATION_FAILED {
                return Err(AppError::InvalidState {
                    current: operation
                        .error
                        .unwrap_or_else(|| "功能包移除操作已失败".to_string()),
                    operation: "重试功能包移除操作".to_string(),
                });
            }
            if operation.state == a4n_db::package::OPERATION_COMPLETED {
                let lock = a4n_process_catalog::PackageStore::new(self.data_dir())
                    .load_lock()
                    .map_err(AppError::ConfigError)?
                    .ok_or_else(|| AppError::InvalidState {
                        current: "已完成移除操作但安装锁不存在".to_string(),
                        operation: "读取功能包移除结果".to_string(),
                    })?;
                let mut remaining_packages = lock
                    .package_ids()
                    .into_iter()
                    .filter_map(|id| PackageId::parse(&id))
                    .collect::<Vec<_>>();
                remaining_packages.sort_by_key(|package| package.as_str());
                return Ok(PackageBundleRemoveSummary {
                    operation_id: operation_id.to_string(),
                    package_id: input.package_id,
                    remaining_packages,
                });
            }
        }
        let current = a4n_db::package::host_package_state(
            self.database.executor(),
            input.package_id.as_str(),
        )
        .await?
        .ok_or_else(|| {
            AppError::NotFound(format!("功能包状态不存在: {}", input.package_id.as_str()))
        })?;
        if current.installation_state != a4n_db::package::INSTALLATION_INSTALLED {
            return Err(package_lifecycle_error(
                input.package_id,
                PackageReasonCode::NotInstalled,
                "功能包尚未安装",
            ));
        }
        if current.host_state != a4n_db::package::HOST_STATE_DISABLED {
            return Err(package_lifecycle_error(
                input.package_id,
                PackageReasonCode::OperationInProgress,
                "移除前必须先停用功能包",
            ));
        }
        if !a4n_db::package::package_workload_snapshot(
            self.database.executor(),
            input.package_id.as_str(),
        )
        .await?
        .is_empty()
        {
            return Err(package_lifecycle_error(
                input.package_id,
                PackageReasonCode::OperationInProgress,
                "功能包仍有在途工作，不能移除",
            ));
        }
        let operation_id = input
            .operation_id
            .clone()
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let operation = a4n_db::package::start_package_artifact_operation(
            self.database.executor(),
            &operation_id,
            input.package_id.as_str(),
            a4n_db::package::ACTION_REMOVE,
            None,
            Some(user_id),
        )
        .await?;
        if operation.state == a4n_db::package::OPERATION_FAILED {
            return Err(AppError::InvalidState {
                current: operation
                    .error
                    .unwrap_or_else(|| "功能包移除操作已失败".to_string()),
                operation: "重试功能包移除操作".to_string(),
            });
        }
        let lock = match a4n_process_catalog::PackageStore::new(self.data_dir())
            .remove_package(input.package_id.as_str())
        {
            Ok(lock) => lock,
            Err(error) => {
                let _ = a4n_db::package::finish_package_artifact_operation(
                    self.database.executor(),
                    &operation_id,
                    operation.status_version,
                    a4n_db::package::OPERATION_FAILED,
                    Some(PackageReasonCode::CapabilityUnavailable.as_str()),
                    Some(&error),
                )
                .await;
                return Err(AppError::ConfigError(error));
            }
        };
        self.initialize_package_states().await?;
        a4n_db::package::finish_package_artifact_operation(
            self.database.executor(),
            &operation_id,
            operation.status_version,
            a4n_db::package::OPERATION_COMPLETED,
            None,
            None,
        )
        .await?;
        let mut remaining_packages = lock
            .package_ids()
            .into_iter()
            .filter_map(|id| PackageId::parse(&id))
            .collect::<Vec<_>>();
        remaining_packages.sort_by_key(|package| package.as_str());
        Ok(PackageBundleRemoveSummary {
            operation_id,
            package_id: input.package_id,
            remaining_packages,
        })
    }

    pub(crate) async fn rollback_package_bundle(
        &self,
        user_id: i64,
        input: RollbackPackageBundleInput,
    ) -> Result<PackageBundleRollbackSummary, AppError> {
        self.require_admin_permission(user_id, AdminPermission::ManageSettings)
            .await?;
        let operation = if let Some(operation) =
            a4n_db::package::package_operation(self.database.executor(), &input.operation_id)
                .await?
        {
            if operation.package_id != input.package_id.as_str()
                || operation.action != a4n_db::package::ACTION_ROLLBACK
            {
                return Err(AppError::InvalidArgument(
                    "operation_id 已绑定到不同的功能包回滚请求".into(),
                ));
            }
            operation
        } else {
            let current = a4n_db::package::host_package_state(
                self.database.executor(),
                input.package_id.as_str(),
            )
            .await?
            .ok_or_else(|| AppError::NotFound("功能包状态不存在".into()))?;
            if current.host_state != a4n_db::package::HOST_STATE_DISABLED
                || !a4n_db::package::package_workload_snapshot(
                    self.database.executor(),
                    input.package_id.as_str(),
                )
                .await?
                .is_empty()
            {
                return Err(package_lifecycle_error(
                    input.package_id,
                    PackageReasonCode::OperationInProgress,
                    "回滚前必须先停用功能包并等待在途任务结束",
                ));
            }
            let target = a4n_process_catalog::PackageStore::new(self.data_dir())
                .rollback_target(input.package_id.as_str())
                .map_err(AppError::ConfigError)?;
            a4n_db::package::start_package_artifact_operation(
                self.database.executor(),
                &input.operation_id,
                input.package_id.as_str(),
                a4n_db::package::ACTION_ROLLBACK,
                target
                    .as_ref()
                    .map(a4n_process_catalog::PackageInstallationEntry::artifact_identity),
                Some(user_id),
            )
            .await?
        };
        let operation = self
            .advance_package_lifecycle(&operation.operation_id)
            .await?;
        if operation.state == a4n_db::package::OPERATION_FAILED {
            return Err(AppError::InvalidState {
                current: operation
                    .error
                    .unwrap_or_else(|| "功能包回滚操作已失败".to_string()),
                operation: "重试功能包回滚操作".to_string(),
            });
        }
        Ok(PackageBundleRollbackSummary {
            operation_id: input.operation_id,
            package_id: input.package_id,
            version: operation.requested_version,
        })
    }

    pub(crate) async fn package_workload_snapshot(
        &self,
        package_id: &str,
    ) -> Result<a4n_db::package::PackageWorkloadSnapshot, AppError> {
        a4n_db::package::package_workload_snapshot(self.database.executor(), package_id).await
    }

    /// Keep shared processes while another package is enabled, transitioning, or unknown.
    async fn package_processes_safe_to_stop(
        &self,
        package_id: PackageId,
    ) -> Result<PackageProcesses, AppError> {
        let mut target = processes_for_package(package_id);
        let states = a4n_db::package::list_host_package_states(self.database.executor()).await?;
        let catalog = package_catalog();
        for definition in catalog
            .packages
            .iter()
            .filter(|definition| definition.id != package_id)
        {
            let may_require_processes = states
                .iter()
                .find(|state| state.package_id == definition.id.as_str())
                .is_none_or(|state| {
                    !matches!(
                        (state.installation_state.as_str(), state.host_state.as_str()),
                        (
                            a4n_db::package::INSTALLATION_MISSING
                                | a4n_db::package::INSTALLATION_INCOMPATIBLE,
                            _
                        ) | (_, a4n_db::package::HOST_STATE_DISABLED)
                    )
                });
            if may_require_processes {
                let retained = processes_for_package(definition.id);
                target
                    .services
                    .retain(|name| !retained.services.contains(name));
                target
                    .workers
                    .retain(|name| !retained.workers.contains(name));
            }
        }
        Ok(target)
    }

    pub(crate) async fn get_package_operation(
        &self,
        user_id: i64,
        operation_id: &str,
    ) -> Result<PackageLifecycleSummary, AppError> {
        self.require_admin_permission(user_id, AdminPermission::ManageSettings)
            .await?;
        let operation = a4n_db::package::package_operation(self.database.executor(), operation_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("功能包操作不存在: {operation_id}")))?;
        package_lifecycle_summary(operation)
    }

    pub(crate) async fn package_preferences(
        &self,
        user_id: i64,
    ) -> Result<PackagePreferencesSummary, AppError> {
        let hidden_package_ids =
            a4n_db::package::package_preference(self.database.executor(), user_id)
                .await?
                .map(|preference| parse_hidden_package_ids(preference.hidden_package_ids))
                .transpose()?
                .unwrap_or_default();
        Ok(PackagePreferencesSummary {
            host_scope: a4n_api_contract::package::HOST_SCOPE.to_string(),
            hidden_package_ids,
        })
    }

    async fn package_command_availability_for(
        &self,
        user_id: i64,
        command: String,
        admission: &CommandAdmission,
    ) -> Result<PackageCommandAvailability, AppError> {
        let state = a4n_db::package::host_package_state(
            self.database.executor(),
            admission.package_id.as_str(),
        )
        .await?;
        let status_version = state
            .as_ref()
            .map(|state| parse_status_version(state.status_version, "读取功能包命令状态"))
            .transpose()?
            .unwrap_or(0);
        let mut reason_code = PackageReasonCode::Allowed;
        let mut available = true;
        let read_or_maintenance = admission.effect == "read"
            || admission.package_category == PackageCommandCategory::Maintenance;

        if admission.auth == "admin" && !self.is_active_admin_user(user_id).await? {
            available = false;
            reason_code = PackageReasonCode::HostAdminRequired;
        } else if let Some(state) = state {
            match installation_state(&state.installation_state) {
                PackageInstallationState::Installed => {}
                PackageInstallationState::Incompatible => {
                    available = false;
                    reason_code = PackageReasonCode::Incompatible;
                }
                PackageInstallationState::Missing | PackageInstallationState::Unknown => {
                    available = false;
                    reason_code = PackageReasonCode::NotInstalled;
                }
            }
            let current_host_state = host_state(&state.host_state)?;
            let retained_access = read_or_maintenance
                && (admission.worker.is_none()
                    || current_host_state == PackageHostState::Disabling);
            if available && !retained_access {
                match current_host_state {
                    PackageHostState::Enabled => {}
                    PackageHostState::Disabled => {
                        available = false;
                        reason_code = PackageReasonCode::Disabled;
                    }
                    PackageHostState::Disabling => {
                        available = false;
                        reason_code = PackageReasonCode::Disabling;
                    }
                    PackageHostState::Enabling => {
                        available = false;
                        reason_code = PackageReasonCode::OperationInProgress;
                    }
                }
            }
        } else {
            available = false;
            reason_code = PackageReasonCode::NotInstalled;
        }

        if available && !read_or_maintenance {
            let dependencies_available = self.dependencies_available(admission.package_id).await?;
            if !dependencies_available
                || !self
                    .required_capabilities_available(admission.required_capabilities)
                    .await
            {
                available = false;
                reason_code = PackageReasonCode::CapabilityUnavailable;
            }
        }
        Ok(PackageCommandAvailability {
            command,
            package_id: admission.package_id,
            category: admission.package_category,
            available,
            reason_code,
            status_version,
        })
    }

    async fn ensure_dependencies_enabled(
        &self,
        definition: &PackageDefinition,
    ) -> Result<(), AppError> {
        if !self.dependencies_available(definition.id).await? {
            return Err(package_lifecycle_error(
                definition.id,
                PackageReasonCode::CapabilityUnavailable,
                "功能包依赖未安装或未启用",
            ));
        }
        Ok(())
    }

    async fn dependencies_available(&self, package_id: PackageId) -> Result<bool, AppError> {
        let definitions = package_catalog().packages;
        let Some(definition) = definitions
            .iter()
            .find(|definition| definition.id == package_id)
        else {
            return Ok(false);
        };
        for dependency in &definition.dependencies {
            let Some(state) =
                a4n_db::package::host_package_state(self.database.executor(), dependency.as_str())
                    .await?
            else {
                return Ok(false);
            };
            if installation_state(&state.installation_state) != PackageInstallationState::Installed
                || host_state(&state.host_state)? != PackageHostState::Enabled
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    async fn required_capabilities_available(&self, capabilities: &[&str]) -> bool {
        for capability in capabilities {
            let Some(service) = service_for_capability(capability) else {
                return false;
            };
            match self.service_manager.health(service).await {
                Ok(health) if health.status == HealthStatus::Healthy => {}
                _ => return false,
            }
        }
        true
    }

    async fn package_health(&self, package_id: PackageId) -> PackageHealth {
        match self.dependencies_available(package_id).await {
            Ok(true) => {}
            Ok(false) => return PackageHealth::Unhealthy,
            Err(_) => return PackageHealth::Unknown,
        }
        let services = services_for_package(package_id);
        if services.is_empty() {
            return PackageHealth::Healthy;
        }
        let mut unknown = false;
        for service in &services {
            match self.service_manager.health(service).await {
                Ok(health) if health.status == HealthStatus::Healthy => {}
                Ok(_) => return PackageHealth::Unhealthy,
                Err(_) => unknown = true,
            }
        }
        if unknown {
            PackageHealth::Unknown
        } else {
            PackageHealth::Healthy
        }
    }
}

#[async_trait::async_trait]
impl a4n_api_contract::package::PackageReadApplicationPort for OrchestratorContext {
    async fn overview(&self) -> Result<Vec<a4n_api_contract::package::PackageOverview>, AppError> {
        self.package_overview().await
    }

    async fn list_command_availability(
        &self,
        user_id: i64,
        input: a4n_api_contract::package::ListPackageCommandAvailabilityInput,
    ) -> Result<Vec<a4n_api_contract::package::PackageCommandAvailability>, AppError> {
        self.list_package_command_availability(user_id, input.commands.as_deref())
            .await
    }

    async fn command_availability(
        &self,
        user_id: i64,
        command: &str,
    ) -> Result<a4n_api_contract::package::PackageCommandAvailability, AppError> {
        self.package_command_availability(user_id, command).await
    }

    async fn execution_enabled(&self, package_id: PackageId) -> Result<bool, AppError> {
        self.package_execution_enabled(package_id).await
    }

    async fn health(&self, package_id: PackageId) -> PackageHealth {
        self.package_health(package_id).await
    }

    fn owned_processes(&self, package_id: PackageId) -> PackageProcesses {
        processes_for_package(package_id)
    }

    async fn processes_safe_to_stop(
        &self,
        package_id: PackageId,
    ) -> Result<PackageProcesses, AppError> {
        self.package_processes_safe_to_stop(package_id).await
    }

    async fn has_workload(&self, package_id: PackageId) -> Result<bool, AppError> {
        Ok(!self
            .package_workload_snapshot(package_id.as_str())
            .await?
            .is_empty())
    }

    async fn pending_lifecycle_operations(
        &self,
    ) -> Result<Vec<a4n_api_contract::package::PackageLifecycleRecoveryItem>, AppError> {
        Ok(self
            .pending_package_lifecycle_operations()
            .await?
            .into_iter()
            .map(
                |operation| a4n_api_contract::package::PackageLifecycleRecoveryItem {
                    operation_id: operation.operation_id,
                    package_id: operation.package_id,
                    action: operation.action,
                    requested_by_user_id: operation.requested_by_user_id,
                },
            )
            .collect())
    }

    async fn operation(
        &self,
        user_id: i64,
        input: a4n_api_contract::package::GetPackageOperationInput,
    ) -> Result<a4n_api_contract::package::PackageLifecycleSummary, AppError> {
        self.get_package_operation(user_id, &input.operation_id)
            .await
    }

    async fn preferences(
        &self,
        user_id: i64,
    ) -> Result<a4n_api_contract::package::PackagePreferencesSummary, AppError> {
        self.package_preferences(user_id).await
    }

    async fn download_progress(
        &self,
        user_id: i64,
        input: a4n_api_contract::package::GetPackageDownloadProgressInput,
    ) -> Result<a4n_api_contract::package::PackageDownloadProgressSummary, AppError> {
        self.package_download_progress(user_id, input).await
    }
}

fn package_definition(package_id: PackageId) -> Result<PackageDefinition, AppError> {
    package_catalog()
        .packages
        .into_iter()
        .find(|package| package.id == package_id)
        .ok_or_else(|| AppError::NotFound(format!("未知功能包: {}", package_id.as_str())))
}

fn package_lifecycle_error(
    package_id: PackageId,
    reason_code: PackageReasonCode,
    message: &str,
) -> AppError {
    AppError::InvalidState {
        current: format!(
            "package_id={} reason_code={} {message}",
            package_id.as_str(),
            reason_code.as_str()
        ),
        operation: "功能包生命周期操作".to_string(),
    }
}

fn lifecycle_action(action: &PackageLifecycleAction) -> Result<&'static str, AppError> {
    match action {
        PackageLifecycleAction::Enable => Ok(a4n_db::package::ACTION_ENABLE),
        PackageLifecycleAction::Disable => Ok(a4n_db::package::ACTION_DISABLE),
        PackageLifecycleAction::Install
        | PackageLifecycleAction::Remove
        | PackageLifecycleAction::Update
        | PackageLifecycleAction::Rollback => Err(AppError::InvalidArgument(
            "安装、更新和移除必须使用对应的 bundle 命令".to_string(),
        )),
    }
}

fn installation_state(value: &str) -> PackageInstallationState {
    match value {
        a4n_db::package::INSTALLATION_INSTALLED => PackageInstallationState::Installed,
        a4n_db::package::INSTALLATION_MISSING => PackageInstallationState::Missing,
        a4n_db::package::INSTALLATION_INCOMPATIBLE => PackageInstallationState::Incompatible,
        _ => PackageInstallationState::Unknown,
    }
}

fn host_state(value: &str) -> Result<PackageHostState, AppError> {
    match value {
        a4n_db::package::HOST_STATE_ENABLED => Ok(PackageHostState::Enabled),
        a4n_db::package::HOST_STATE_DISABLED => Ok(PackageHostState::Disabled),
        a4n_db::package::HOST_STATE_ENABLING => Ok(PackageHostState::Enabling),
        a4n_db::package::HOST_STATE_DISABLING => Ok(PackageHostState::Disabling),
        other => Err(AppError::InvalidState {
            current: format!("未知功能包 Host 状态: {other}"),
            operation: "读取功能包状态".to_string(),
        }),
    }
}

fn parse_status_version(value: i64, operation: &str) -> Result<u64, AppError> {
    u64::try_from(value).map_err(|_| AppError::InvalidState {
        current: format!("功能包状态版本无效: {value}"),
        operation: operation.to_string(),
    })
}

fn package_lifecycle_summary(
    operation: HostPackageOperationRecord,
) -> Result<PackageLifecycleSummary, AppError> {
    let action = match operation.action.as_str() {
        "enable" => PackageLifecycleAction::Enable,
        "disable" => PackageLifecycleAction::Disable,
        "install" => PackageLifecycleAction::Install,
        "remove" => PackageLifecycleAction::Remove,
        "update" => PackageLifecycleAction::Update,
        "rollback" => PackageLifecycleAction::Rollback,
        other => {
            return Err(AppError::InvalidState {
                current: format!("未知功能包操作动作: {other}"),
                operation: "读取功能包操作".to_string(),
            });
        }
    };
    let state = match operation.state.as_str() {
        a4n_db::package::OPERATION_PENDING => PackageLifecycleState::Pending,
        a4n_db::package::OPERATION_DRAINING => PackageLifecycleState::Draining,
        a4n_db::package::OPERATION_WAITING_EXTERNAL => PackageLifecycleState::WaitingExternal,
        a4n_db::package::OPERATION_FAILED => PackageLifecycleState::Failed,
        a4n_db::package::OPERATION_COMPLETED => PackageLifecycleState::Completed,
        other => {
            return Err(AppError::InvalidState {
                current: format!("未知功能包操作状态: {other}"),
                operation: "读取功能包操作".to_string(),
            });
        }
    };
    Ok(PackageLifecycleSummary {
        operation_id: operation.operation_id,
        action,
        state,
        requested_version: operation.requested_version,
        status_version: parse_status_version(operation.status_version, "读取功能包操作")?,
        reason_code: operation
            .reason_code
            .as_deref()
            .map(parse_reason_code)
            .transpose()?,
        error: operation.error,
    })
}

fn parse_reason_code(value: &str) -> Result<PackageReasonCode, AppError> {
    [
        PackageReasonCode::Allowed,
        PackageReasonCode::NotInstalled,
        PackageReasonCode::Incompatible,
        PackageReasonCode::Disabled,
        PackageReasonCode::Disabling,
        PackageReasonCode::CapabilityUnavailable,
        PackageReasonCode::MaintenanceUnavailable,
        PackageReasonCode::PermissionDenied,
        PackageReasonCode::HostAdminRequired,
        PackageReasonCode::OperationInProgress,
        PackageReasonCode::VersionConflict,
        PackageReasonCode::UnknownCommand,
    ]
    .into_iter()
    .find(|reason| reason.as_str() == value)
    .ok_or_else(|| AppError::InvalidState {
        current: format!("未知功能包原因码: {value}"),
        operation: "读取功能包状态".to_string(),
    })
}

fn parse_hidden_package_ids(value: serde_json::Value) -> Result<Vec<PackageId>, AppError> {
    let values = value.as_array().ok_or_else(|| AppError::InvalidState {
        current: "功能包偏好不是 JSON 数组".to_string(),
        operation: "读取功能包偏好".to_string(),
    })?;
    values
        .iter()
        .map(|value| {
            value
                .as_str()
                .and_then(PackageId::parse)
                .ok_or_else(|| AppError::InvalidState {
                    current: "功能包偏好包含未知 ID".to_string(),
                    operation: "读取功能包偏好".to_string(),
                })
        })
        .collect()
}

fn service_for_capability(capability: &str) -> Option<&'static str> {
    a4n_process_catalog::service_catalog_entry_ref(capability).map(|entry| entry.name.as_str())
}

fn services_for_package(package_id: PackageId) -> Vec<String> {
    processes_for_package(package_id).services
}

fn processes_for_package(package_id: PackageId) -> PackageProcesses {
    let selection =
        a4n_process_catalog::resolve_capability_package_set(&[package_id.as_str().to_string()])
            .expect("embedded capability dependencies must be valid");
    PackageProcesses {
        services: selection.services,
        workers: selection.workers,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use a4n_db::package::{
        ensure_host_package_states, host_package_state, start_package_lifecycle,
    };
    use a4n_migration::test_support::connect_test_database;
    use std::sync::Arc;
    use uuid::Uuid;

    #[test]
    fn package_state_parsing_rejects_invalid_persisted_values() {
        assert_eq!(
            host_state(a4n_db::package::HOST_STATE_ENABLED).unwrap(),
            PackageHostState::Enabled
        );
        assert!(host_state("unknown").is_err());
        assert!(parse_status_version(-1, "test").is_err());
    }

    #[tokio::test]
    async fn artifact_recovery_completes_an_already_switched_rollback() {
        use a4n_process_catalog::{
            PACKAGE_INSTALLATION_LOCK_SCHEMA_VERSION, PackageInstallationEntry,
            PackageInstallationLock, PackageStore, resolve_capability_package_set,
            write_package_installation_lock_atomic,
        };

        let database = Arc::new(connect_test_database().await);
        let directory = a4n_test_support::process::SidecarProcessTestDir::new("package-rollback");
        let context = crate::test_support::TestOrchestratorBuilder::new(database.clone())
            .with_config(a4n_config::app_config::AppConfig {
                data_dir: directory.path().into(),
                ..Default::default()
            })
            .build()
            .await;
        let package_id = PackageId::LineageView.as_str();
        let store = PackageStore::new(directory.path());
        let switched = PackageInstallationLock {
            schema_version: PACKAGE_INSTALLATION_LOCK_SCHEMA_VERSION,
            packages: resolve_capability_package_set(&[package_id.into()])
                .unwrap()
                .packages
                .into_iter()
                .map(|id| PackageInstallationEntry {
                    root: if id == package_id {
                        "bundles/lineage-v1"
                    } else {
                        "builtin"
                    }
                    .into(),
                    id,
                    version: "1.0.0".into(),
                    manifest_sha256: "a".repeat(64),
                })
                .collect(),
        };
        write_package_installation_lock_atomic(&store.lock_path(), &switched).unwrap();
        context.initialize_package_states().await.unwrap();
        context
            .record_package_startup_failure(PackageId::LineageView, "disabled fixture".into())
            .await
            .unwrap();
        let manifest = "a".repeat(64);
        let update_id = Uuid::new_v4().to_string();
        a4n_db::package::start_package_artifact_operation(
            database.as_ref(),
            &update_id,
            package_id,
            a4n_db::package::ACTION_UPDATE,
            Some(("1.0.0", &"b".repeat(64))),
            None,
        )
        .await
        .unwrap();
        let interrupted = context.advance_package_lifecycle(&update_id).await.unwrap();
        assert_eq!(interrupted.state, a4n_db::package::OPERATION_FAILED);
        assert_eq!(store.load_lock().unwrap().as_ref(), Some(&switched));

        let operation_id = Uuid::new_v4().to_string();
        a4n_db::package::start_package_artifact_operation(
            database.as_ref(),
            &operation_id,
            package_id,
            a4n_db::package::ACTION_ROLLBACK,
            Some(("1.0.0", &manifest)),
            None,
        )
        .await
        .unwrap();

        let finished = context
            .advance_package_lifecycle(&operation_id)
            .await
            .unwrap();
        assert_eq!(finished.state, a4n_db::package::OPERATION_COMPLETED);
        assert_eq!(store.load_lock().unwrap(), Some(switched));
    }

    #[tokio::test]
    async fn failed_first_activation_recovers_the_previous_package_version() {
        use a4n_api_contract::package::PackageMutationApplicationPort;
        use a4n_db::package as db;
        use a4n_process_catalog::{
            PACKAGE_BUNDLE_MANIFEST_FILE, PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION,
            PACKAGE_INSTALLATION_LOCK_SCHEMA_VERSION, PackageBundleManifest,
            PackageInstallationEntry, PackageInstallationLock, PackageStore,
            resolve_capability_package_set, write_package_installation_lock_atomic,
        };

        let database = Arc::new(connect_test_database().await);
        let conn = database.as_ref();
        let directory =
            a4n_test_support::process::SidecarProcessTestDir::new("package-update-failed");
        let context = crate::test_support::TestOrchestratorBuilder::new(database.clone())
            .with_config(a4n_config::app_config::AppConfig {
                data_dir: directory.path().into(),
                ..Default::default()
            })
            .build()
            .await;
        let package = PackageId::LineageView;
        let package_id = package.as_str();
        let store = PackageStore::new(directory.path());
        let manifest = serde_json::to_vec(&PackageBundleManifest {
            schema_version: PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION,
            package_ids: vec![package_id.into()],
            version: "1.0.0".into(),
            required_core_libraries: Default::default(),
            files: Vec::new(),
        })
        .unwrap();
        let manifest_sha256 = format!("{:x}", sha2::Sha256::digest(&manifest));
        let old_root = store.lock_path().parent().unwrap().join("bundles/old");
        std::fs::create_dir_all(&old_root).unwrap();
        std::fs::write(old_root.join(PACKAGE_BUNDLE_MANIFEST_FILE), manifest).unwrap();
        let previous = PackageInstallationLock {
            schema_version: PACKAGE_INSTALLATION_LOCK_SCHEMA_VERSION,
            packages: resolve_capability_package_set(&[package_id.into()])
                .unwrap()
                .packages
                .into_iter()
                .map(|id| PackageInstallationEntry {
                    root: if id == package_id {
                        "bundles/old"
                    } else {
                        "builtin"
                    }
                    .into(),
                    id,
                    version: "1.0.0".into(),
                    manifest_sha256: manifest_sha256.clone(),
                })
                .collect(),
        };
        let mut updated = previous.clone();
        let entry = updated
            .packages
            .iter_mut()
            .find(|entry| entry.id == package_id)
            .unwrap();
        entry.root = "bundles/updated".into();
        let update_sha256 = "b".repeat(64);
        entry.manifest_sha256 = update_sha256.clone();
        let bundle = store.lock_path().parent().unwrap().join(&entry.root);
        write_package_installation_lock_atomic(&bundle.join(".package-rollback.json"), &previous)
            .unwrap();
        write_package_installation_lock_atomic(&store.lock_path(), &updated).unwrap();
        context.initialize_package_states().await.unwrap();
        context
            .record_package_startup_failure(package, "disabled fixture".into())
            .await
            .unwrap();
        let update = db::start_package_artifact_operation(
            conn,
            "update",
            package_id,
            db::ACTION_UPDATE,
            Some(("1.0.0", &update_sha256)),
            Some(7),
        )
        .await
        .unwrap();
        db::finish_package_artifact_operation(
            conn,
            "update",
            update.status_version,
            db::OPERATION_COMPLETED,
            None,
            None,
        )
        .await
        .unwrap();

        let state = db::host_package_state(conn, package_id)
            .await
            .unwrap()
            .unwrap();
        db::start_package_lifecycle(
            conn,
            "enable",
            package_id,
            db::ACTION_ENABLE,
            None,
            7,
            state.status_version,
        )
        .await
        .unwrap();
        context
            .fail_enable("enable", "Worker stopped before readiness")
            .await
            .unwrap();
        context
            .fail_enable("enable", "repeated completion")
            .await
            .unwrap();
        let [rollback]: [a4n_domain::package::HostPackageOperationRecord; 1] =
            db::pending_package_operations(conn)
                .await
                .unwrap()
                .try_into()
                .unwrap();
        let failure = db::package_operation(conn, "enable")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(failure.state, db::OPERATION_FAILED);
        assert_eq!(
            failure.error.as_deref(),
            Some("Worker stopped before readiness")
        );
        assert_eq!(rollback.action, db::ACTION_ROLLBACK);
        assert_eq!(
            rollback.requested_artifact(),
            Some(("1.0.0", manifest_sha256.as_str()))
        );
        assert_eq!(store.load_lock().unwrap(), Some(updated));
        let state = db::host_package_state(conn, package_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(state.host_state, db::HOST_STATE_DISABLED);
        assert!(
            db::start_package_lifecycle(
                conn,
                "retry",
                package_id,
                db::ACTION_ENABLE,
                None,
                7,
                state.status_version
            )
            .await
            .is_err()
        );

        let completed = context
            .advance_package_lifecycle(&rollback.operation_id)
            .await
            .unwrap();
        assert_eq!(completed.state, db::OPERATION_COMPLETED);
        let restored = store.load_lock().unwrap().unwrap();
        assert_eq!(restored.packages.len(), previous.packages.len());
        assert!(
            previous
                .packages
                .iter()
                .all(|entry| restored.packages.contains(entry))
        );
        let state = db::host_package_state(conn, package_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(state.host_state, db::HOST_STATE_DISABLED);
        assert_eq!(state.installed_version.as_deref(), Some("1.0.0"));
        assert!(
            db::pending_package_operations(conn)
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn startup_keeps_core_enabled_and_closes_optional_admission() {
        let database = Arc::new(connect_test_database().await);
        let context = crate::test_support::TestOrchestratorBuilder::new(database.clone())
            .build()
            .await;
        let packages = package_catalog().packages;
        ensure_host_package_states(
            database.as_ref(),
            &packages
                .iter()
                .map(|package| package.id.as_str().to_string())
                .collect::<Vec<_>>(),
        )
        .await
        .unwrap();
        a4n_api_contract::package::PackageMutationApplicationPort::prepare_startup(&context)
            .await
            .unwrap();
        for package in packages {
            let current = host_package_state(database.as_ref(), package.id.as_str())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                current.host_state,
                if package.required {
                    "enabled"
                } else {
                    "enabling"
                }
            );
            assert_eq!(
                context.package_execution_enabled(package.id).await.unwrap(),
                package.required
            );
        }
    }

    #[tokio::test]
    async fn optional_package_startup_failure_disables_only_that_package_and_records_reason() {
        let database = Arc::new(connect_test_database().await);
        let context = crate::test_support::TestOrchestratorBuilder::new(Arc::clone(&database))
            .build()
            .await;
        ensure_host_package_states(
            database.as_ref(),
            &package_catalog()
                .packages
                .iter()
                .map(|package| package.id.as_str().to_string())
                .collect::<Vec<_>>(),
        )
        .await
        .unwrap();
        context
            .record_package_startup_failure(
                PackageId::Video,
                "video worker readiness failed".into(),
            )
            .await
            .unwrap();
        let state = host_package_state(database.as_ref(), PackageId::Video.as_str())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(state.host_state, a4n_db::package::HOST_STATE_DISABLED);
        let operation =
            a4n_db::package::latest_package_operation(database.as_ref(), PackageId::Video.as_str())
                .await
                .unwrap()
                .unwrap();
        assert_eq!(operation.state, a4n_db::package::OPERATION_FAILED);
        assert_eq!(operation.requested_by_user_id, None);
        assert_eq!(
            operation.reason_code.as_deref(),
            Some("capability_unavailable")
        );
        assert!(operation.error.unwrap().contains("readiness failed"));
        context
            .record_package_startup_failure(
                PackageId::LineageView,
                "source-snapshot-worker exited".into(),
            )
            .await
            .unwrap();
        let source_read = context
            .package_command_availability(1, "list_source_snapshot_chapters")
            .await
            .unwrap();
        assert_eq!(source_read.package_id, PackageId::LineageView);
        assert!(!source_read.available);
        assert_eq!(source_read.reason_code, PackageReasonCode::Disabled);
        let overview = context.package_overview().await.unwrap();
        assert_eq!(
            overview
                .iter()
                .find(|package| package.package_id == PackageId::Video)
                .unwrap()
                .health,
            PackageHealth::Unhealthy
        );
        assert_eq!(
            host_package_state(database.as_ref(), PackageId::AiWorkflow.as_str())
                .await
                .unwrap()
                .unwrap()
                .host_state,
            a4n_db::package::HOST_STATE_ENABLED
        );

        let repair = start_package_lifecycle(
            database.as_ref(),
            &Uuid::new_v4().to_string(),
            PackageId::Video.as_str(),
            "enable",
            None,
            7,
            state.status_version,
        )
        .await
        .unwrap();
        assert_eq!(repair.requested_by_user_id, Some(7));
        assert!(repair.error.is_none());
    }

    #[tokio::test]
    async fn required_package_startup_failure_keeps_state_and_operation_ledger_unchanged() {
        let database = Arc::new(connect_test_database().await);
        let context = crate::test_support::TestOrchestratorBuilder::new(Arc::clone(&database))
            .build()
            .await;
        ensure_host_package_states(database.as_ref(), &[PackageId::Platform.as_str().into()])
            .await
            .unwrap();
        let before = host_package_state(database.as_ref(), PackageId::Platform.as_str())
            .await
            .unwrap()
            .unwrap();
        assert!(
            context
                .record_package_startup_failure(PackageId::Platform, "failed".into())
                .await
                .is_err()
        );
        let after = host_package_state(database.as_ref(), PackageId::Platform.as_str())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(before, after);
        assert!(
            a4n_db::package::latest_package_operation(
                database.as_ref(),
                PackageId::Platform.as_str()
            )
            .await
            .unwrap()
            .is_none()
        );
    }

    #[tokio::test]
    async fn package_process_sets_keep_shared_dependencies_and_close_inactive_admission() {
        let database = Arc::new(connect_test_database().await);
        let context = crate::test_support::TestOrchestratorBuilder::new(Arc::clone(&database))
            .build()
            .await;
        let ids = package_catalog()
            .packages
            .iter()
            .map(|definition| definition.id.as_str().into())
            .collect::<Vec<_>>();
        ensure_host_package_states(database.as_ref(), &ids)
            .await
            .unwrap();
        let video = host_package_state(database.as_ref(), PackageId::Video.as_str())
            .await
            .unwrap()
            .unwrap();
        start_package_lifecycle(
            database.as_ref(),
            &Uuid::new_v4().to_string(),
            PackageId::Video.as_str(),
            "disable",
            None,
            7,
            video.status_version,
        )
        .await
        .unwrap();
        assert!(
            !context
                .package_execution_enabled(PackageId::Video)
                .await
                .unwrap()
        );
        assert!(
            context
                .package_execution_enabled(PackageId::Agent)
                .await
                .unwrap()
        );
        let safe = context
            .package_processes_safe_to_stop(PackageId::Video)
            .await
            .unwrap();
        assert_eq!(
            safe.workers,
            ["video-record-worker"],
            "disabling Video can stop its own worker and keeps shared workers"
        );
        assert!(
            safe.services.is_empty(),
            "other enabled packages still require the shared providers"
        );
        a4n_db::package::reconcile_package_installation_state(
            database.as_ref(),
            PackageId::Agent.as_str(),
            a4n_db::package::INSTALLATION_MISSING,
        )
        .await
        .unwrap();
        assert!(
            !context
                .package_execution_enabled(PackageId::Agent)
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn worker_reads_and_cancel_close_after_drain_but_remain_available_while_draining() {
        let database = Arc::new(connect_test_database().await);
        let context = crate::test_support::TestOrchestratorBuilder::new(Arc::clone(&database))
            .build()
            .await;
        let user_id = crate::test_support::create_test_user(database.as_ref()).await;
        ensure_host_package_states(
            database.as_ref(),
            &[
                PackageId::Manga.as_str().into(),
                PackageId::Platform.as_str().into(),
            ],
        )
        .await
        .unwrap();
        let state = host_package_state(database.as_ref(), PackageId::Manga.as_str())
            .await
            .unwrap()
            .unwrap();
        let operation = start_package_lifecycle(
            database.as_ref(),
            &Uuid::new_v4().to_string(),
            "manga",
            "disable",
            None,
            user_id,
            state.status_version,
        )
        .await
        .unwrap();
        let commands = [
            "get_manga_pipeline_status",
            "list_manga_page_prompts",
            "cancel_manga_pipeline",
        ];
        for command in commands {
            assert!(
                context
                    .package_command_availability(user_id, command)
                    .await
                    .unwrap()
                    .available
            );
        }
        a4n_db::package::finish_package_lifecycle(
            database.as_ref(),
            &operation.operation_id,
            operation.status_version,
            a4n_db::package::OPERATION_COMPLETED,
            a4n_db::package::HOST_STATE_DISABLED,
            None,
            None,
            None,
        )
        .await
        .unwrap();
        for command in commands {
            let availability = context
                .package_command_availability(user_id, command)
                .await
                .unwrap();
            assert!(!availability.available, "{command}");
            assert_eq!(availability.reason_code, PackageReasonCode::Disabled);
        }
        assert!(
            context
                .package_command_availability(user_id, "list_chapters")
                .await
                .unwrap()
                .reason_code
                != PackageReasonCode::Disabled
        );
    }

    #[tokio::test]
    async fn package_execution_admission_rejects_a_package_being_disabled() {
        let database = Arc::new(connect_test_database().await);
        let context = crate::test_support::TestOrchestratorBuilder::new(Arc::clone(&database))
            .build()
            .await;
        ensure_host_package_states(
            database.as_ref(),
            &[
                PackageId::Agent.as_str().to_string(),
                PackageId::AiWorkflow.as_str().to_string(),
            ],
        )
        .await
        .expect("初始化 Agent 功能包状态");

        context
            .ensure_package_execution_enabled(PackageId::Agent)
            .await
            .expect("启用中的 Agent 应允许执行");

        let state = host_package_state(database.as_ref(), PackageId::Agent.as_str())
            .await
            .expect("读取 Agent 功能包状态")
            .expect("Agent 功能包状态必须存在");
        start_package_lifecycle(
            database.as_ref(),
            &Uuid::new_v4().to_string(),
            PackageId::Agent.as_str(),
            "disable",
            None,
            7,
            state.status_version,
        )
        .await
        .expect("创建 Agent 停用操作");

        let error = context
            .ensure_package_execution_enabled(PackageId::Agent)
            .await
            .expect_err("停用中的 Agent 不得创建新执行");
        assert!(
            error
                .to_string()
                .contains("package_id=agent reason_code=disabling")
        );
    }

    #[tokio::test]
    async fn package_execution_admission_rejects_a_disabled_dependency() {
        let database = Arc::new(connect_test_database().await);
        let context = crate::test_support::TestOrchestratorBuilder::new(Arc::clone(&database))
            .build()
            .await;
        ensure_host_package_states(
            database.as_ref(),
            &[
                PackageId::Agent.as_str().to_string(),
                PackageId::AiWorkflow.as_str().to_string(),
            ],
        )
        .await
        .expect("初始化 Agent 及其依赖功能包状态");

        let dependency = host_package_state(database.as_ref(), PackageId::AiWorkflow.as_str())
            .await
            .expect("读取 AI workflow 功能包状态")
            .expect("AI workflow 功能包状态必须存在");
        start_package_lifecycle(
            database.as_ref(),
            &Uuid::new_v4().to_string(),
            PackageId::AiWorkflow.as_str(),
            "disable",
            None,
            7,
            dependency.status_version,
        )
        .await
        .expect("创建 AI workflow 停用操作");

        let error = context
            .ensure_package_execution_enabled(PackageId::Agent)
            .await
            .expect_err("依赖停用中的 Agent 不得创建新执行");
        assert!(
            error
                .to_string()
                .contains("package_id=agent reason_code=capability_unavailable")
        );
    }
}
