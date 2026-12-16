use crate::prompt_override::ProjectOverrideIdentity;
use sea_orm::{ConnectionTrait, DbBackend, DbErr, Statement};

pub struct ProjectPromptRevisionInput<'a> {
    pub identity: &'a ProjectOverrideIdentity,
    pub author_user_id: i64,
    pub content: &'a str,
    pub is_override: bool,
}

pub struct ProjectPromptRevision {
    pub id: i64,
    pub source: String,
    pub is_override: bool,
    pub author: String,
    pub timestamp: String,
}

pub async fn save_project_revision(
    db: &impl ConnectionTrait,
    input: ProjectPromptRevisionInput<'_>,
) -> Result<(), DbErr> {
    let latest = db.query_one(Statement::from_sql_and_values(DbBackend::Postgres,
        "SELECT definition_source, is_override FROM prompt_project_revision WHERE project_id = $1 AND prompt_name = $2 ORDER BY id DESC LIMIT 1",
        [input.identity.project_id.into(), input.identity.name.clone().into()])).await?;
    if let Some(latest) = latest
        && latest.try_get::<String>("", "definition_source")? == input.content
        && latest.try_get::<bool>("", "is_override")? == input.is_override
    {
        return Ok(());
    }
    db.execute(Statement::from_sql_and_values(DbBackend::Postgres,
        "INSERT INTO prompt_project_revision (project_id, prompt_name, definition_source, is_override, author_user_id) VALUES ($1, $2, $3, $4, $5)",
        [input.identity.project_id.into(), input.identity.name.clone().into(), input.content.into(), input.is_override.into(), input.author_user_id.into()])).await?;
    Ok(())
}

pub async fn project_revision_history(
    db: &impl ConnectionTrait,
    identity: &ProjectOverrideIdentity,
) -> Result<Vec<ProjectPromptRevision>, DbErr> {
    db.query_all(Statement::from_sql_and_values(DbBackend::Postgres,
        "SELECT r.id, r.definition_source, r.is_override, r.created_at, COALESCE(u.username, '已删除用户') AS username FROM prompt_project_revision r LEFT JOIN \"user\" u ON u.id = r.author_user_id
         WHERE r.project_id = $1 AND r.prompt_name = $2 ORDER BY r.id DESC LIMIT 30",
        [identity.project_id.into(), identity.name.clone().into()])).await?.into_iter().map(|row| Ok(ProjectPromptRevision {
            id: row.try_get("", "id")?, source: row.try_get("", "definition_source")?, is_override: row.try_get("", "is_override")?,
            author: row.try_get("", "username")?, timestamp: row.try_get::<chrono::NaiveDateTime>("", "created_at")?.and_utc().to_rfc3339(),
        })).collect()
}
