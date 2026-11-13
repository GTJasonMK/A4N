mod theme_system;

use super::types::*;
use sea_orm::ConnectionTrait;
use theme_system::{import_system_setting_row, import_theme_row};

/// The caller owns the transaction covering provider bindings and settings.
pub async fn import_settings_all_configs_in(
    db: &impl ConnectionTrait,
    rows: SettingsAllConfigRows,
    overwrite: bool,
) -> Result<SettingsAllConfigImportCounts, SettingsAllConfigImportError> {
    let now = chrono::Utc::now().naive_utc();
    let mut counts = SettingsAllConfigImportCounts::default();
    for row in rows.themes {
        counts
            .theme
            .record(import_theme_row(db, row, overwrite, now).await?);
    }
    for row in rows.system_settings {
        counts
            .system_settings
            .record(import_system_setting_row(db, row, overwrite, now).await?);
    }
    Ok(counts)
}
