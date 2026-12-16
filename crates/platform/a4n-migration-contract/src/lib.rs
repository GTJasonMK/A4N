use serde::{Deserialize, Serialize};

pub const PREFLIGHT_UPDATE_COMMAND: &str = "preflight-update";
pub const CANVAS_PROJECT_SPLIT: &str = "canvas_project_split";

pub fn migration_requires_data_backup(name: &str) -> bool {
    name == CANVAS_PROJECT_SPLIT
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct UpdateDataMigrationPreflight {
    pub name: String,
    pub affected_projects: usize,
    pub media_files_to_copy: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct UpdateMigrationPreflight {
    pub pending_schema_migrations: Vec<String>,
    pub pending_data_migrations: Vec<String>,
    pub migrations: Vec<UpdateDataMigrationPreflight>,
}
