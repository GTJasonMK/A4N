use super::types::*;
use a4n_db_models::models::{ai::system_settings, user::theme_config};
use a4n_error::AppError;
use sea_orm::{ConnectionTrait, EntityTrait};

pub async fn settings_all_config_rows(
    db: &impl ConnectionTrait,
) -> Result<SettingsAllConfigRows, AppError> {
    let themes = theme_config::Entity::find()
        .all(db)
        .await?
        .into_iter()
        .map(|row| {
            Ok(SettingsAllThemeRow {
                user_id: row.user_id,
                name: row.name,
                mode: row
                    .mode
                    .parse::<a4n_domain::ThemeMode>()
                    .map_err(|error| AppError::ConfigError(error.to_string()))?,
                document: serde_json::from_value::<a4n_domain::ThemeDocument>(row.theme_document)?
                    .without_resource_references(),
                is_system_default: row.is_system_default,
                is_active: row.is_active,
            })
        })
        .collect::<Result<_, AppError>>()?;
    let system_settings = system_settings::Entity::find()
        .all(db)
        .await?
        .into_iter()
        .filter(|row| !is_retired_system_setting_key(&row.key))
        .map(|row| SettingsAllSystemSettingRow {
            key: row.key,
            value: row.value,
            category: row.category,
            description: row.description,
        })
        .collect();
    Ok(SettingsAllConfigRows {
        themes,
        system_settings,
    })
}
