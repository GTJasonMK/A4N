use super::*;
use a4n_process_catalog::{PackageInstallationEntry, PackageStore};
use std::collections::HashSet;

impl OrchestratorContext {
    pub(crate) async fn record_package_startup_failure(
        &self,
        package_id: PackageId,
        error: String,
    ) -> Result<(), AppError> {
        if package_definition(package_id)?.required {
            return Err(package_lifecycle_error(
                package_id,
                PackageReasonCode::CapabilityUnavailable,
                &format!("核心功能包启动失败: {error}"),
            ));
        }
        a4n_db::package::record_package_startup_failure(
            self.database.executor(),
            package_id.as_str(),
            &error,
        )
        .await
        .map(|_| ())
    }

    pub(crate) async fn initialize_package_states(&self) -> Result<(), AppError> {
        let catalog = package_catalog();
        let package_ids = catalog
            .packages
            .iter()
            .map(|package| package.id.as_str().to_string())
            .collect::<Vec<_>>();
        let installation_lock = a4n_process_catalog::PackageStore::new(self.data_dir())
            .load_lock()
            .map_err(AppError::ConfigError)?;
        let installed_versions = installation_lock.as_ref().map(|lock| {
            lock.packages
                .iter()
                .map(|package| (package.id.as_str(), package.version.as_str()))
                .collect::<std::collections::HashMap<_, _>>()
        });
        let selected_packages = match installation_lock.as_ref() {
            Some(lock) => Some(lock.package_ids()),
            None => a4n_process_catalog::selected_package_ids_from_release_manifest()
                .map_err(AppError::ConfigError)?,
        };
        a4n_db::package::ensure_host_package_states(self.database.executor(), &package_ids).await?;
        for package in catalog.packages {
            // Installation is a file/manifest fact. Service configuration only
            // controls enablement and must not make an absent package appear installed.
            let installed = package_is_installed(
                package.id.as_str(),
                package.required,
                selected_packages.as_ref(),
            );
            a4n_db::package::reconcile_package_installation_state(
                self.database.executor(),
                package.id.as_str(),
                if installed {
                    a4n_db::package::INSTALLATION_INSTALLED
                } else {
                    a4n_db::package::INSTALLATION_MISSING
                },
            )
            .await?;
            a4n_db::package::reconcile_package_installed_version(
                self.database.executor(),
                package.id.as_str(),
                installed_versions
                    .as_ref()
                    .and_then(|versions| versions.get(package.id.as_str()).copied()),
            )
            .await?;
        }
        Ok(())
    }

    pub(crate) async fn start_package_lifecycle(
        &self,
        user_id: i64,
        input: StartPackageLifecycleInput,
    ) -> Result<PackageLifecycleSummary, AppError> {
        self.require_admin_permission(user_id, AdminPermission::ManageSettings)
            .await?;
        let action = lifecycle_action(&input.action)?;
        let requested_version = input
            .expected_status_version
            .map(|version| {
                i64::try_from(version)
                    .map_err(|_| AppError::InvalidArgument("expectedStatusVersion 超出范围".into()))
            })
            .transpose()?;
        let expected_version = requested_version.unwrap_or(i64::MAX);
        if a4n_db::package::package_operation(self.database.executor(), &input.operation_id)
            .await?
            .is_some()
        {
            let operation = a4n_db::package::start_package_lifecycle(
                self.database.executor(),
                &input.operation_id,
                input.package_id.as_str(),
                action,
                input.requested_version.clone(),
                user_id,
                expected_version,
            )
            .await?;
            return package_lifecycle_summary(operation);
        }
        let definition = package_definition(input.package_id)?;
        if definition.required && input.action == PackageLifecycleAction::Disable {
            return Err(package_lifecycle_error(
                input.package_id,
                PackageReasonCode::PermissionDenied,
                "必装功能包不可停用",
            ));
        }
        let current = a4n_db::package::host_package_state(
            self.database.executor(),
            input.package_id.as_str(),
        )
        .await?
        .ok_or_else(|| {
            AppError::NotFound(format!("功能包状态不存在: {}", input.package_id.as_str()))
        })?;
        if input.action == PackageLifecycleAction::Enable
            && !matches!(
                installation_state(&current.installation_state),
                PackageInstallationState::Installed
            )
        {
            return Err(package_lifecycle_error(
                input.package_id,
                match installation_state(&current.installation_state) {
                    PackageInstallationState::Incompatible => PackageReasonCode::Incompatible,
                    _ => PackageReasonCode::NotInstalled,
                },
                "功能包未处于可启用状态",
            ));
        }
        if input.action == PackageLifecycleAction::Enable {
            self.ensure_dependencies_enabled(&definition).await?;
        }
        let expected_version = requested_version.unwrap_or(current.status_version);
        let operation = a4n_db::package::start_package_lifecycle(
            self.database.executor(),
            &input.operation_id,
            input.package_id.as_str(),
            action,
            input.requested_version,
            user_id,
            expected_version,
        )
        .await?;

        package_lifecycle_summary(operation)
    }

    pub(crate) async fn advance_package_lifecycle(
        &self,
        operation_id: &str,
    ) -> Result<HostPackageOperationRecord, AppError> {
        let operation = a4n_db::package::package_operation(self.database.executor(), operation_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("功能包操作不存在: {operation_id}")))?;
        if matches!(
            operation.state.as_str(),
            a4n_db::package::OPERATION_COMPLETED | a4n_db::package::OPERATION_FAILED
        ) {
            return Ok(operation);
        }

        if matches!(
            operation.action.as_str(),
            a4n_db::package::ACTION_INSTALL
                | a4n_db::package::ACTION_REMOVE
                | a4n_db::package::ACTION_UPDATE
                | a4n_db::package::ACTION_ROLLBACK
        ) {
            return self.reconcile_package_artifact_operation(operation).await;
        }

        if operation.action == "enable" {
            return a4n_db::package::finish_package_lifecycle(
                self.database.executor(),
                &operation.operation_id,
                operation.status_version,
                a4n_db::package::OPERATION_COMPLETED,
                a4n_db::package::HOST_STATE_ENABLED,
                None,
                None,
                None,
            )
            .await;
        }

        let package_id = operation.package_id.clone();
        let workload =
            a4n_db::package::package_workload_snapshot(self.database.executor(), &package_id)
                .await?;
        for task in workload
            .generation_tasks
            .iter()
            .filter(|task| task.status != "finalizing")
        {
            let outcome = self
                .request_generation_destructive_cancel(task)
                .await
                .map_err(|error| AppError::InvalidState {
                    current: format!("功能包 {package_id} generation 排空失败: {error}"),
                    operation: "推进功能包停用操作".to_string(),
                })?;
            if matches!(
                outcome,
                crate::generation::terminal::GenerationTerminalWriteOutcome::NoLiveSession
            ) {
                self.interrupt_generation_destructive_task(
                    task,
                    a4n_service_protocol::InterruptionReason::SessionOwnerLost,
                    "功能包停用时 generation 执行 owner 已丢失".to_string(),
                )
                .await
                .map_err(|error| AppError::InvalidState {
                    current: format!("功能包 {package_id} generation 恢复收尾失败: {error}"),
                    operation: "推进功能包停用操作".to_string(),
                })?;
            }
        }
        for task_id in &workload.queue_task_ids {
            self.task_queue.cancel_persisted_task(task_id).await?;
        }
        for run_id in &workload.agent_run_ids {
            // Package recovery also runs when the Agent binary cannot start.
            a4n_db::agent::cancel_run_tree(
                self.database.executor(),
                *run_id,
                Some("功能包停用，取消 Agent run"),
            )
            .await
            .map_err(|error| AppError::InvalidState {
                current: error.to_string(),
                operation: format!("功能包 {package_id} 排空 Agent run {run_id}"),
            })?;
        }

        let remaining =
            a4n_db::package::package_workload_snapshot(self.database.executor(), &package_id)
                .await?;
        if remaining.is_empty() {
            return a4n_db::package::update_package_lifecycle_progress(
                self.database.executor(),
                &operation.operation_id,
                operation.status_version,
                a4n_db::package::OPERATION_DRAINING,
                None,
                Some("工作已排空，等待 managed service 安全停止"),
            )
            .await;
        }
        let next_state = if remaining.has_external_work() {
            a4n_db::package::OPERATION_WAITING_EXTERNAL
        } else {
            a4n_db::package::OPERATION_DRAINING
        };
        let reason = if remaining.unknown_task_ids.is_empty() {
            None
        } else {
            Some(PackageReasonCode::MaintenanceUnavailable.as_str())
        };
        a4n_db::package::update_package_lifecycle_progress(
            self.database.executor(),
            &operation.operation_id,
            operation.status_version,
            next_state,
            reason,
            Some("仍有在途工作，继续保持停用准入关闭"),
        )
        .await
    }

    async fn update_rollback_target(
        &self,
        package_id: &str,
    ) -> Result<Option<PackageInstallationEntry>, AppError> {
        let db = self.database.executor();
        let Some(update) = a4n_db::package::latest_completed_package_change(db, package_id)
            .await?
            .filter(|last| last.action == a4n_db::package::ACTION_UPDATE)
        else {
            return Ok(None);
        };
        let Some(target) = update.requested_artifact() else {
            return Ok(None);
        };
        let store = PackageStore::new(self.data_dir());
        let lock = store.load_lock().map_err(AppError::ConfigError)?;
        if !lock.as_ref().is_some_and(|lock| {
            lock.packages
                .iter()
                .any(|entry| entry.id == package_id && entry.artifact_identity() == target)
        }) {
            return Ok(None);
        }
        store
            .rollback_target(package_id)
            .map_err(AppError::ConfigError)
    }

    async fn reconcile_package_artifact_operation(
        &self,
        operation: HostPackageOperationRecord,
    ) -> Result<HostPackageOperationRecord, AppError> {
        let store = PackageStore::new(self.data_dir());
        let lock = store.load_lock().map_err(AppError::ConfigError)?;
        let installed = lock.as_ref().and_then(|lock| {
            lock.packages
                .iter()
                .find(|entry| entry.id == operation.package_id)
                .map(PackageInstallationEntry::artifact_identity)
        });
        let requested = operation.requested_artifact();
        let mut failure = "目标清单尚未切换，需重新提交功能包文件操作".to_string();
        let mut reason = PackageReasonCode::NotInstalled;
        let complete = match operation.action.as_str() {
            a4n_db::package::ACTION_REMOVE => installed.is_none(),
            a4n_db::package::ACTION_INSTALL
            | a4n_db::package::ACTION_UPDATE
            | a4n_db::package::ACTION_ROLLBACK
                if requested.is_none()
                    && (operation.action != a4n_db::package::ACTION_ROLLBACK
                        || operation.requested_version.is_some()
                        || operation.requested_manifest_sha256.is_some()) =>
            {
                failure = "文件操作缺少目标清单身份，需重新提交".to_string();
                false
            }
            a4n_db::package::ACTION_INSTALL | a4n_db::package::ACTION_UPDATE => {
                installed == requested
            }
            a4n_db::package::ACTION_ROLLBACK if installed == requested => true,
            a4n_db::package::ACTION_ROLLBACK => {
                match store.rollback_last_install(&operation.package_id, requested) {
                    Ok(_) => true,
                    Err(error) => {
                        failure = error;
                        reason = PackageReasonCode::CapabilityUnavailable;
                        false
                    }
                }
            }
            _ => false,
        };
        if complete {
            self.initialize_package_states().await?;
            return a4n_db::package::finish_package_artifact_operation(
                self.database.executor(),
                &operation.operation_id,
                operation.status_version,
                a4n_db::package::OPERATION_COMPLETED,
                None,
                None,
            )
            .await;
        }
        a4n_db::package::finish_package_artifact_operation(
            self.database.executor(),
            &operation.operation_id,
            operation.status_version,
            a4n_db::package::OPERATION_FAILED,
            Some(reason.as_str()),
            Some(&failure),
        )
        .await
    }

    pub(crate) async fn finalize_package_disable(
        &self,
        operation_id: &str,
    ) -> Result<HostPackageOperationRecord, AppError> {
        let operation = a4n_db::package::package_operation(self.database.executor(), operation_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("功能包操作不存在: {operation_id}")))?;
        if matches!(
            operation.state.as_str(),
            a4n_db::package::OPERATION_COMPLETED | a4n_db::package::OPERATION_FAILED
        ) {
            return Ok(operation);
        }
        if operation.action != "disable" {
            return Err(AppError::InvalidState {
                current: format!("功能包操作 {} 不是停用操作", operation.operation_id),
                operation: "提交功能包停用终态".to_string(),
            });
        }
        let remaining = a4n_db::package::package_workload_snapshot(
            self.database.executor(),
            &operation.package_id,
        )
        .await?;
        if !remaining.is_empty() {
            return self.advance_package_lifecycle(operation_id).await;
        }
        a4n_db::package::finish_package_lifecycle(
            self.database.executor(),
            &operation.operation_id,
            operation.status_version,
            a4n_db::package::OPERATION_COMPLETED,
            a4n_db::package::HOST_STATE_DISABLED,
            None,
            None,
            None,
        )
        .await
    }

    pub(crate) async fn update_package_preferences(
        &self,
        user_id: i64,
        input: UpdatePackagePreferencesInput,
    ) -> Result<PackagePreferencesSummary, AppError> {
        let catalog = package_catalog();
        let requested = input.hidden_package_ids.into_iter().collect::<HashSet<_>>();
        if requested.iter().any(|package| package.is_required()) {
            return Err(AppError::InvalidArgument("必装功能包不能隐藏".to_string()));
        }
        let hidden_package_ids = catalog
            .packages
            .into_iter()
            .map(|package| package.id)
            .filter(|package| requested.contains(package))
            .collect::<Vec<_>>();
        a4n_db::package::upsert_package_preference(
            self.database.executor(),
            user_id,
            serde_json::to_value(
                hidden_package_ids
                    .iter()
                    .map(|package| package.as_str())
                    .collect::<Vec<_>>(),
            )?,
        )
        .await?;
        self.package_preferences(user_id).await
    }
}

fn package_is_installed(
    package_id: &str,
    required: bool,
    selected_packages: Option<&std::collections::HashSet<String>>,
) -> bool {
    selected_packages
        .map(|packages| packages.contains(package_id))
        .unwrap_or(required)
}

#[cfg(test)]
mod tests {
    use super::package_is_installed;
    use std::collections::HashSet;

    #[test]
    fn package_installation_does_not_follow_service_configuration() {
        let selected = HashSet::from(["video".to_string()]);
        assert!(package_is_installed("platform", true, None));
        assert!(!package_is_installed("video", false, None));
        assert!(package_is_installed("video", false, Some(&selected)));
        assert!(!package_is_installed("manga", false, Some(&selected)));
    }
}

#[async_trait::async_trait]
impl a4n_api_contract::package::PackageMutationApplicationPort for OrchestratorContext {
    async fn initialize_states(&self) -> Result<(), AppError> {
        self.initialize_package_states().await
    }

    async fn prepare_startup(&self) -> Result<(), AppError> {
        let optional = package_catalog()
            .packages
            .into_iter()
            .filter(|package| !package.required)
            .map(|package| package.id.as_str().to_string())
            .collect::<Vec<_>>();
        a4n_db::package::prepare_package_startup(self.database.executor(), &optional).await
    }

    async fn record_startup_failure(
        &self,
        package_id: PackageId,
        error: String,
    ) -> Result<(), AppError> {
        self.record_package_startup_failure(package_id, error).await
    }

    async fn install_bundle(
        &self,
        user_id: i64,
        input: a4n_api_contract::package::InstallPackageBundleInput,
    ) -> Result<a4n_api_contract::package::PackageBundleInstallSummary, AppError> {
        self.install_package_bundle(user_id, input).await
    }

    async fn remove_bundle(
        &self,
        user_id: i64,
        input: a4n_api_contract::package::RemovePackageBundleInput,
    ) -> Result<a4n_api_contract::package::PackageBundleRemoveSummary, AppError> {
        self.remove_package_bundle(user_id, input).await
    }

    async fn rollback_bundle(
        &self,
        user_id: i64,
        input: a4n_api_contract::package::RollbackPackageBundleInput,
    ) -> Result<a4n_api_contract::package::PackageBundleRollbackSummary, AppError> {
        self.rollback_package_bundle(user_id, input).await
    }

    async fn ensure_execution_enabled(&self, package_id: PackageId) -> Result<(), AppError> {
        self.ensure_package_execution_enabled(package_id).await
    }

    async fn start_lifecycle(
        &self,
        user_id: i64,
        input: StartPackageLifecycleInput,
    ) -> Result<PackageLifecycleSummary, AppError> {
        self.start_package_lifecycle(user_id, input).await
    }

    async fn advance_lifecycle(
        &self,
        operation_id: &str,
    ) -> Result<PackageLifecycleSummary, AppError> {
        package_lifecycle_summary(self.advance_package_lifecycle(operation_id).await?)
    }

    async fn fail_enable(&self, operation_id: &str, error: &str) -> Result<(), AppError> {
        let db = self.database.executor();
        let operation = a4n_db::package::package_operation(db, operation_id)
            .await?
            .filter(|operation| operation.action == a4n_db::package::ACTION_ENABLE)
            .ok_or_else(|| AppError::NotFound(format!("功能包启用操作不存在: {operation_id}")))?;
        if operation.state != a4n_db::package::OPERATION_PENDING {
            return Ok(());
        }
        let (rollback, message) = match self.update_rollback_target(&operation.package_id).await {
            Ok(target) => (target, error.to_string()),
            Err(rollback) => (None, format!("{error}，无法安排回滚: {rollback}")),
        };
        a4n_db::package::finish_package_lifecycle(
            db,
            operation_id,
            operation.status_version,
            a4n_db::package::OPERATION_FAILED,
            a4n_db::package::HOST_STATE_DISABLED,
            Some(PackageReasonCode::CapabilityUnavailable.as_str()),
            Some(&message),
            rollback
                .as_ref()
                .map(PackageInstallationEntry::artifact_identity),
        )
        .await?;
        Ok(())
    }

    async fn finalize_disable(&self, operation_id: &str) -> Result<(), AppError> {
        self.finalize_package_disable(operation_id)
            .await
            .map(|_| ())
    }

    async fn update_preferences(
        &self,
        user_id: i64,
        input: a4n_api_contract::package::UpdatePackagePreferencesInput,
    ) -> Result<a4n_api_contract::package::PackagePreferencesSummary, AppError> {
        self.update_package_preferences(user_id, input).await
    }

    async fn cancel_download(
        &self,
        user_id: i64,
        input: a4n_api_contract::package::CancelPackageDownloadInput,
    ) -> Result<a4n_api_contract::package::PackageDownloadProgressSummary, AppError> {
        self.cancel_package_download(user_id, input).await
    }
}
