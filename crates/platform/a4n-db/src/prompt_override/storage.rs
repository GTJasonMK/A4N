use std::collections::HashSet;

use a4n_db_models::models::{ai::system_settings, project::novel_project};
use chrono::Utc;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect, Set, sea_query::OnConflict};
use serde_json::Value;

use super::identity::{project_override_key, validate_project_override_content};
use super::types::database;
use super::{ProjectOverrideIdentity, PromptOverrideDbError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MissingProjectMessage {
    Command,
}

pub async fn load_project_override_persisted_content(
    db: &impl sea_orm::ConnectionTrait,
    identity: &ProjectOverrideIdentity,
) -> Result<Option<String>, PromptOverrideDbError> {
    ensure_project_exists(db, identity.project_id, MissingProjectMessage::Command).await?;
    let key = project_override_key(identity);
    let record = system_settings::Entity::find()
        .filter(system_settings::Column::Key.eq(&key))
        .one(db)
        .await
        .map_err(|source| database("读取项目提示词覆盖失败", source))?;
    let Some(record) = record else {
        return Ok(None);
    };
    let content = project_override_record_content(&record)?;
    Ok(Some(content))
}

/// Compare and write in SQL so a concurrent editor cannot overwrite a newer definition.
pub async fn compare_and_set_project_override(
    db: &impl sea_orm::ConnectionTrait,
    identity: &ProjectOverrideIdentity,
    content: Option<&str>,
    expected_version: Option<&str>,
) -> Result<(), PromptOverrideDbError> {
    if let Some(content) = content {
        validate_project_override_content(content)?;
    }
    let previous = load_project_override_persisted_content(db, identity).await?;
    if previous
        .as_deref()
        .map(a4n_domain::source_text_hash)
        .as_deref()
        != expected_version
    {
        return Err(super::types::invalid_argument(
            "项目提示词已被其他编辑更新，请刷新后重试",
        ));
    }
    let key = project_override_key(identity);
    let changed = match (previous, content) {
        (Some(previous), Some(content)) => system_settings::Entity::update_many()
            .col_expr(
                system_settings::Column::Value,
                sea_orm::sea_query::Expr::value(Value::String(content.into())),
            )
            .col_expr(
                system_settings::Column::UpdatedAt,
                sea_orm::sea_query::Expr::value(Utc::now().naive_utc()),
            )
            .filter(system_settings::Column::Key.eq(key))
            .filter(
                sea_orm::sea_query::Expr::col(system_settings::Column::Value)
                    .cast_as(sea_orm::sea_query::Alias::new("jsonb"))
                    .eq(Value::String(previous)),
            )
            .exec(db)
            .await
            .map(|result| result.rows_affected),
        (Some(previous), None) => system_settings::Entity::delete_many()
            .filter(system_settings::Column::Key.eq(key))
            .filter(
                sea_orm::sea_query::Expr::col(system_settings::Column::Value)
                    .cast_as(sea_orm::sea_query::Alias::new("jsonb"))
                    .eq(Value::String(previous)),
            )
            .exec(db)
            .await
            .map(|result| result.rows_affected),
        (None, Some(content)) => system_settings::Entity::insert(system_settings::ActiveModel {
            key: Set(key),
            value: Set(Value::String(content.into())),
            category: Set(system_settings::PROMPT_OVERRIDE_CATEGORY.into()),
            description: Set(Some(format!(
                "项目 {} 提示词覆盖：{}",
                identity.project_id, identity.name
            ))),
            updated_at: Set(Utc::now().naive_utc()),
            ..Default::default()
        })
        .on_conflict(
            OnConflict::column(system_settings::Column::Key)
                .do_nothing()
                .to_owned(),
        )
        .do_nothing()
        .exec(db)
        .await
        .map(|result| match result {
            sea_orm::TryInsertResult::Inserted(_) => 1,
            _ => 0,
        }),
        (None, None) => return Ok(()),
    }
    .map_err(|source| database("保存项目提示词失败", source))?;
    if changed != 1 {
        return Err(super::types::invalid_argument(
            "项目提示词已被其他编辑更新，请刷新后重试",
        ));
    }
    Ok(())
}

pub(super) async fn ensure_project_exists(
    db: &impl sea_orm::ConnectionTrait,
    project_id: i64,
    missing_message: MissingProjectMessage,
) -> Result<(), PromptOverrideDbError> {
    let exists = novel_project::Entity::find_by_id(project_id)
        .select_only()
        .column(novel_project::Column::Id)
        .into_tuple::<i64>()
        .one(db)
        .await
        .map_err(crate::project::ProjectMutationError::Database)?
        .is_some();
    if exists {
        return Ok(());
    }

    match missing_message {
        MissingProjectMessage::Command => Err(PromptOverrideDbError::NotFound(format!(
            "项目不存在: {project_id}"
        ))),
    }
}

pub(super) async fn ensure_hydration_projects_exist(
    db: &impl sea_orm::ConnectionTrait,
    project_ids: &[i64],
) -> Result<(), PromptOverrideDbError> {
    let requested_ids = project_ids.iter().copied().collect::<HashSet<_>>();
    if requested_ids.is_empty() {
        return Ok(());
    }

    let existing_ids = novel_project::Entity::find()
        .select_only()
        .column(novel_project::Column::Id)
        .filter(novel_project::Column::Id.is_in(requested_ids.iter().copied()))
        .into_tuple::<i64>()
        .all(db)
        .await
        .map_err(crate::project::ProjectMutationError::Database)?
        .into_iter()
        .collect::<HashSet<_>>();

    if let Some(project_id) = project_ids
        .iter()
        .find(|project_id| !existing_ids.contains(project_id))
    {
        return Err(PromptOverrideDbError::NotFound(format!(
            "提示词覆盖关联项目不存在: {project_id}"
        )));
    }

    Ok(())
}

pub(super) async fn all_prompt_override_settings(
    db: &impl sea_orm::ConnectionTrait,
) -> Result<Vec<system_settings::Model>, PromptOverrideDbError> {
    system_settings::Entity::find()
        .filter(
            system_settings::Column::Key.starts_with(system_settings::PROMPT_OVERRIDE_KEY_PREFIX),
        )
        .all(db)
        .await
        .map_err(|source| database("读取系统设置中的项目提示词覆盖失败", source))
}

pub(super) async fn project_prompt_override_settings(
    db: &impl sea_orm::ConnectionTrait,
    project_id: i64,
) -> Result<Vec<system_settings::Model>, PromptOverrideDbError> {
    system_settings::Entity::find()
        .filter(
            system_settings::Column::Key
                .starts_with(system_settings::prompt_override_key_prefix(project_id)),
        )
        .all(db)
        .await
        .map_err(|source| database("读取项目提示词覆盖失败", source))
}

pub(super) fn project_override_record_content(
    record: &system_settings::Model,
) -> Result<String, PromptOverrideDbError> {
    let content = record.value.as_str().ok_or_else(|| {
        super::types::invalid_argument(format!("提示词覆盖记录 value 必须是字符串: {}", record.key))
    })?;

    validate_project_override_content(content)?;

    Ok(content.to_string())
}
