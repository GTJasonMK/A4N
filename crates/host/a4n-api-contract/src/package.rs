use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const PACKAGE_CONTRACT_VERSION: u32 = 7;
pub const HOST_SCOPE: &str = "a4n-server";

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum PackageId {
    Platform,
    NovelManagement,
    Export,
    AiWorkflow,
    ImageGeneration,
    QdrantLocal,
    VectorRag,
    EmbeddingApi,
    EmbeddingLocal,
    LineageView,
    Agent,
    Manga,
    Video,
    VideoProvider,
    Galgame,
    Canvas,
    ExternalImport,
}

impl PackageId {
    pub fn is_required(self) -> bool {
        a4n_capability_catalog::capability_package_entry_ref(self.as_str())
            .expect("user package must have a capability manifest")
            .required
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Platform => "platform",
            Self::NovelManagement => "novel-management",
            Self::Export => "export",
            Self::AiWorkflow => "ai-workflow",
            Self::ImageGeneration => "image-generation",
            Self::QdrantLocal => "qdrant-local",
            Self::VectorRag => "vector-rag",
            Self::EmbeddingApi => "embedding-api",
            Self::EmbeddingLocal => "embedding-local",
            Self::LineageView => "lineage-view",
            Self::Agent => "agent",
            Self::Manga => "manga",
            Self::Video => "video",
            Self::VideoProvider => "video-provider",
            Self::Galgame => "galgame",
            Self::Canvas => "canvas",
            Self::ExternalImport => "external-import",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "platform" => Some(Self::Platform),
            "novel-management" => Some(Self::NovelManagement),
            "export" => Some(Self::Export),
            "ai-workflow" => Some(Self::AiWorkflow),
            "image-generation" => Some(Self::ImageGeneration),
            "qdrant-local" => Some(Self::QdrantLocal),
            "vector-rag" => Some(Self::VectorRag),
            "embedding-api" => Some(Self::EmbeddingApi),
            "embedding-local" => Some(Self::EmbeddingLocal),
            "lineage-view" => Some(Self::LineageView),
            "agent" => Some(Self::Agent),
            "manga" => Some(Self::Manga),
            "video" => Some(Self::Video),
            "video-provider" => Some(Self::VideoProvider),
            "galgame" => Some(Self::Galgame),
            "canvas" => Some(Self::Canvas),
            "external-import" => Some(Self::ExternalImport),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PackageCommandCategory {
    Normal,
    Generation,
    Maintenance,
}

impl PackageCommandCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Generation => "generation",
            Self::Maintenance => "maintenance",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub struct PackageDefinition {
    pub id: PackageId,
    pub required: bool,
    pub dependencies: Vec<PackageId>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub struct PackageCatalog {
    pub contract_version: u32,
    pub host_scope: String,
    pub packages: Vec<PackageDefinition>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PackageInstallationState {
    Installed,
    Missing,
    Incompatible,
    Unknown,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PackageHostState {
    Enabled,
    Disabled,
    Enabling,
    Disabling,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PackageHealth {
    Healthy,
    Unhealthy,
    Unknown,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PackageLifecycleAction {
    Enable,
    Disable,
    Install,
    Remove,
    Update,
    Rollback,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PackageLifecycleState {
    Pending,
    Draining,
    WaitingExternal,
    Failed,
    Completed,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PackageReasonCode {
    Allowed,
    NotInstalled,
    Incompatible,
    Disabled,
    Disabling,
    CapabilityUnavailable,
    MaintenanceUnavailable,
    PermissionDenied,
    HostAdminRequired,
    OperationInProgress,
    VersionConflict,
    UnknownCommand,
}

impl PackageReasonCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Allowed => "allowed",
            Self::NotInstalled => "not_installed",
            Self::Incompatible => "incompatible",
            Self::Disabled => "disabled",
            Self::Disabling => "disabling",
            Self::CapabilityUnavailable => "capability_unavailable",
            Self::MaintenanceUnavailable => "maintenance_unavailable",
            Self::PermissionDenied => "permission_denied",
            Self::HostAdminRequired => "host_admin_required",
            Self::OperationInProgress => "operation_in_progress",
            Self::VersionConflict => "version_conflict",
            Self::UnknownCommand => "unknown_command",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub struct PackageLifecycleSummary {
    pub operation_id: String,
    pub action: PackageLifecycleAction,
    pub state: PackageLifecycleState,
    pub requested_version: Option<String>,
    pub status_version: u64,
    pub reason_code: Option<PackageReasonCode>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageLifecycleRecoveryItem {
    pub operation_id: String,
    pub package_id: String,
    pub action: String,
    pub requested_by_user_id: Option<i64>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub struct PackageOverview {
    pub package_id: PackageId,
    pub required: bool,
    pub installation: PackageInstallationState,
    pub installed_version: Option<String>,
    pub host_state: PackageHostState,
    pub health: PackageHealth,
    pub status_version: u64,
    pub lifecycle: Option<PackageLifecycleSummary>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub struct PackageCommandAvailability {
    pub command: String,
    pub package_id: PackageId,
    pub category: PackageCommandCategory,
    pub available: bool,
    pub reason_code: PackageReasonCode,
    pub status_version: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ListPackageCommandAvailabilityInput {
    #[serde(default)]
    pub commands: Option<Vec<String>>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StartPackageLifecycleInput {
    pub package_id: PackageId,
    pub action: PackageLifecycleAction,
    #[serde(default)]
    pub requested_version: Option<String>,
    #[serde(default)]
    pub expected_status_version: Option<u64>,
    pub operation_id: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct InstallPackageBundleInput {
    #[serde(default)]
    pub operation_id: Option<String>,
    #[serde(default)]
    pub bundle_path: Option<String>,
    #[serde(default)]
    pub bundle_url: Option<String>,
    #[serde(default)]
    pub bundle_sha256: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ListAvailablePackagesInput {
    #[serde(default)]
    pub refresh: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub struct AvailablePackageSummary {
    pub package_id: PackageId,
    pub version: String,
    pub dependencies: Vec<PackageId>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub struct PackageRegistrySummary {
    pub core_version: String,
    pub target: String,
    pub expires_at: u64,
    pub packages: Vec<AvailablePackageSummary>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct InstallRegistryPackageInput {
    pub package_id: PackageId,
    pub version: String,
    pub operation_id: String,
    #[serde(default)]
    pub resume: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub struct PackageBundleInstallSummary {
    pub operation_id: String,
    pub packages: Vec<PackageId>,
    pub version: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RemovePackageBundleInput {
    pub package_id: PackageId,
    #[serde(default)]
    pub operation_id: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub struct PackageBundleRemoveSummary {
    pub operation_id: String,
    pub package_id: PackageId,
    pub remaining_packages: Vec<PackageId>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RollbackPackageBundleInput {
    pub package_id: PackageId,
    pub operation_id: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub struct PackageBundleRollbackSummary {
    pub operation_id: String,
    pub package_id: PackageId,
    pub version: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PackageDownloadState {
    Pending,
    Downloading,
    Ready,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub struct PackageDownloadProgressSummary {
    pub operation_id: String,
    pub state: PackageDownloadState,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GetPackageDownloadProgressInput {
    pub operation_id: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CancelPackageDownloadInput {
    pub operation_id: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GetPackageOperationInput {
    pub operation_id: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
pub struct PackagePreferencesSummary {
    pub host_scope: String,
    pub hidden_package_ids: Vec<PackageId>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct UpdatePackagePreferencesInput {
    pub hidden_package_ids: Vec<PackageId>,
}

#[derive(Debug, Default, Clone)]
pub struct PackageProcesses {
    pub services: Vec<String>,
    pub workers: Vec<String>,
}

/// Host-facing package state read boundary.
///
/// Lifecycle ownership remains with the Host/Orchestrator integration, while
/// Runtime receives only stable package state projections and read decisions.
#[async_trait::async_trait]
pub trait PackageReadApplicationPort: Send + Sync {
    async fn overview(&self) -> Result<Vec<PackageOverview>, a4n_error::AppError>;

    async fn list_command_availability(
        &self,
        user_id: i64,
        input: ListPackageCommandAvailabilityInput,
    ) -> Result<Vec<PackageCommandAvailability>, a4n_error::AppError>;

    async fn command_availability(
        &self,
        user_id: i64,
        command: &str,
    ) -> Result<PackageCommandAvailability, a4n_error::AppError>;

    async fn execution_enabled(&self, package_id: PackageId) -> Result<bool, a4n_error::AppError>;

    async fn health(&self, package_id: PackageId) -> PackageHealth;

    fn owned_processes(&self, package_id: PackageId) -> PackageProcesses;

    async fn processes_safe_to_stop(
        &self,
        package_id: PackageId,
    ) -> Result<PackageProcesses, a4n_error::AppError>;

    async fn has_workload(&self, package_id: PackageId) -> Result<bool, a4n_error::AppError>;

    async fn pending_lifecycle_operations(
        &self,
    ) -> Result<Vec<PackageLifecycleRecoveryItem>, a4n_error::AppError>;

    async fn operation(
        &self,
        user_id: i64,
        input: GetPackageOperationInput,
    ) -> Result<PackageLifecycleSummary, a4n_error::AppError>;

    async fn preferences(
        &self,
        user_id: i64,
    ) -> Result<PackagePreferencesSummary, a4n_error::AppError>;

    async fn download_progress(
        &self,
        user_id: i64,
        input: GetPackageDownloadProgressInput,
    ) -> Result<PackageDownloadProgressSummary, a4n_error::AppError>;
}

/// Host-facing package lifecycle and preference mutation boundary.
#[async_trait::async_trait]
pub trait PackageMutationApplicationPort: Send + Sync {
    async fn initialize_states(&self) -> Result<(), a4n_error::AppError>;

    async fn prepare_startup(&self) -> Result<(), a4n_error::AppError>;

    async fn record_startup_failure(
        &self,
        package_id: PackageId,
        error: String,
    ) -> Result<(), a4n_error::AppError>;

    async fn install_bundle(
        &self,
        user_id: i64,
        input: InstallPackageBundleInput,
    ) -> Result<PackageBundleInstallSummary, a4n_error::AppError>;

    async fn remove_bundle(
        &self,
        user_id: i64,
        input: RemovePackageBundleInput,
    ) -> Result<PackageBundleRemoveSummary, a4n_error::AppError>;

    async fn rollback_bundle(
        &self,
        user_id: i64,
        input: RollbackPackageBundleInput,
    ) -> Result<PackageBundleRollbackSummary, a4n_error::AppError>;

    async fn ensure_execution_enabled(
        &self,
        package_id: PackageId,
    ) -> Result<(), a4n_error::AppError>;

    async fn start_lifecycle(
        &self,
        user_id: i64,
        input: StartPackageLifecycleInput,
    ) -> Result<PackageLifecycleSummary, a4n_error::AppError>;

    async fn advance_lifecycle(
        &self,
        operation_id: &str,
    ) -> Result<PackageLifecycleSummary, a4n_error::AppError>;

    async fn fail_enable(&self, operation_id: &str, error: &str)
    -> Result<(), a4n_error::AppError>;

    async fn finalize_disable(&self, operation_id: &str) -> Result<(), a4n_error::AppError>;

    async fn update_preferences(
        &self,
        user_id: i64,
        input: UpdatePackagePreferencesInput,
    ) -> Result<PackagePreferencesSummary, a4n_error::AppError>;

    async fn cancel_download(
        &self,
        user_id: i64,
        input: CancelPackageDownloadInput,
    ) -> Result<PackageDownloadProgressSummary, a4n_error::AppError>;
}

pub fn package_catalog() -> PackageCatalog {
    PackageCatalog {
        contract_version: PACKAGE_CONTRACT_VERSION,
        host_scope: HOST_SCOPE.to_string(),
        packages: a4n_capability_catalog::capability_package_catalog()
            .expect("embedded capability catalog must be valid")
            .into_iter()
            .filter(|package| package.kind == a4n_capability_catalog::CapabilityPackageKind::User)
            .map(|package| PackageDefinition {
                id: PackageId::parse(&package.id).expect("known user package id"),
                required: package.required,
                dependencies: package
                    .dependencies
                    .iter()
                    .filter_map(|id| PackageId::parse(id))
                    .collect(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::{PackageId, package_catalog};

    #[test]
    fn catalog_requires_only_platform_and_keeps_business_packages_optional() {
        let catalog = package_catalog();
        assert_eq!(catalog.packages.len(), 17);
        assert_eq!(
            catalog
                .packages
                .iter()
                .filter(|package| package.required)
                .count(),
            3
        );
        assert!(
            catalog
                .packages
                .iter()
                .all(|package| package.required == package.id.is_required())
        );
        assert_eq!(catalog.packages[1].dependencies, vec![PackageId::Platform]);
    }
}
