use chrono::NaiveDateTime;

#[derive(Debug, Clone, PartialEq)]
pub struct HostPackageOperationRecord {
    pub operation_id: String,
    pub host_scope: String,
    pub package_id: String,
    pub action: String,
    pub state: String,
    pub requested_version: Option<String>,
    pub requested_manifest_sha256: Option<String>,
    pub requested_by_user_id: Option<i64>,
    pub status_version: i64,
    pub reason_code: Option<String>,
    pub error: Option<String>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

impl HostPackageOperationRecord {
    pub fn requested_artifact(&self) -> Option<(&str, &str)> {
        self.requested_version
            .as_deref()
            .zip(self.requested_manifest_sha256.as_deref())
    }
}
