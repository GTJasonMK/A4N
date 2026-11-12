use a4n_domain::{ThemeDocument, ThemeMode};
use sea_orm::DbErr;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub(crate) fn is_retired_system_setting_key(key: &str) -> bool {
    key == "web_search"
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsAllConfigRows {
    pub themes: Vec<SettingsAllThemeRow>,
    pub system_settings: Vec<SettingsAllSystemSettingRow>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsAllThemeRow {
    pub user_id: Option<i64>,
    pub name: String,
    pub mode: ThemeMode,
    pub document: ThemeDocument,
    pub is_system_default: bool,
    pub is_active: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsAllSystemSettingRow {
    pub key: String,
    pub value: Value,
    pub category: String,
    pub description: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettingsAllImportTableCounts {
    pub imported: usize,
    pub skipped: usize,
}

impl SettingsAllImportTableCounts {
    pub fn record(&mut self, imported: bool) {
        if imported {
            self.imported += 1;
        } else {
            self.skipped += 1;
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettingsAllConfigImportCounts {
    pub theme: SettingsAllImportTableCounts,
    pub system_settings: SettingsAllImportTableCounts,
}

#[derive(Debug, thiserror::Error)]
pub enum SettingsAllConfigImportError {
    #[error("{0}")]
    InvalidArgument(String),
    #[error("{operation}: {source}")]
    Database {
        operation: &'static str,
        #[source]
        source: DbErr,
    },
}

pub(super) fn settings_all_config_database(
    operation: &'static str,
    source: DbErr,
) -> SettingsAllConfigImportError {
    SettingsAllConfigImportError::Database { operation, source }
}
