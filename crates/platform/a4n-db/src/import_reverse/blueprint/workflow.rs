use a4n_domain::project::ProjectStatus;
use chrono::Utc;
use sea_orm::{DatabaseTransaction, TransactionTrait};

use super::apply_reverse_blueprint_record;
use crate::import_reverse::{
    ImportReverseDbError, ReverseBlueprintApplyDraft, ReverseBlueprintApplyRecord,
    ReverseBlueprintApplyResult,
};
use crate::outline::OutlineGenerationSourceRows;

pub(crate) async fn apply_reverse_blueprint_records(
    db: &DatabaseTransaction,
    locked_sources: &OutlineGenerationSourceRows,
    draft: ReverseBlueprintApplyDraft,
) -> Result<ReverseBlueprintApplyResult, ImportReverseDbError> {
    let project_id = locked_sources.project.id;
    crate::blueprint::validate_blueprint_project(&locked_sources.project, "归纳正式蓝图")?;
    let next_version = crate::blueprint::next_blueprint_version_record(
        db,
        project_id,
        locked_sources
            .blueprint
            .as_ref()
            .map(|blueprint| blueprint.current_version.as_str()),
    )
    .await?;
    let now = Utc::now().naive_utc();
    let record = ReverseBlueprintApplyRecord {
        applied_at: now,
        title: draft.title,
        genre: draft.genre,
        style: draft.style,
        tone: draft.tone,
        target_audience: draft.target_audience,
        one_sentence_summary: draft.one_sentence_summary,
        full_synopsis: draft.full_synopsis,
        world_setting: draft.world_setting,
        current_version: next_version,
    };
    let blueprint = apply_reverse_blueprint_record(db, project_id, &record).await?;

    crate::project::merge_blueprint_characters(db, project_id, draft.characters, now).await?;
    crate::project::merge_blueprint_relationships(db, project_id, draft.relationships, now).await?;
    crate::character::sync_character_profiles_from_blueprint(db, project_id, now)
        .await
        .map_err(|error| match error {
            crate::character::CharacterProfileSeedError::Database(error) => {
                ImportReverseDbError::Database(error)
            }
            crate::character::CharacterProfileSeedError::Internal(message) => {
                ImportReverseDbError::Internal(message)
            }
        })?;
    let characters = crate::project::blueprint_characters_for_project(db, project_id).await?;
    let relationships = crate::project::blueprint_relationships_for_project(db, project_id).await?;
    let snapshot =
        crate::blueprint::blueprint_version_snapshot(&blueprint, &characters, &relationships);
    let raw_blueprint = serde_json::to_string_pretty(&snapshot).map_err(|error| {
        ImportReverseDbError::InvalidArgument(format!("序列化蓝图快照失败: {error}"))
    })?;
    crate::blueprint::insert_blueprint_version_record(
        db,
        crate::blueprint::InsertBlueprintVersionInput {
            project_id,
            version: record.current_version.clone(),
            change_description: "依据当前正式资料归纳蓝图".to_string(),
            blueprint_data: snapshot,
            now,
            created_by: "system".to_string(),
        },
    )
    .await?;
    let project_status = ProjectStatus::parse(&locked_sources.project.status).ok_or_else(|| {
        ImportReverseDbError::InvalidArgument(format!(
            "项目状态无效: {}",
            locked_sources.project.status
        ))
    })?;
    crate::blueprint::sync_project_after_blueprint_record(
        db,
        crate::blueprint::SyncProjectAfterBlueprintInput {
            project_id,
            title: blueprint.title.clone(),
            status: project_status,
            raw_blueprint,
            now,
        },
    )
    .await?;

    Ok(ReverseBlueprintApplyResult {
        character_count: characters.len(),
        relationship_count: relationships.len(),
        version: record.current_version,
    })
}

pub async fn apply_reverse_blueprint_records_transaction<T>(
    db: &T,
    project_id: i64,
    draft: ReverseBlueprintApplyDraft,
) -> Result<ReverseBlueprintApplyResult, ImportReverseDbError>
where
    T: TransactionTrait,
{
    let txn = db.begin().await?;
    let sources = crate::outline::load_outline_generation_source_rows_for_update(&txn, project_id)
        .await?
        .ok_or_else(|| ImportReverseDbError::NotFound(format!("项目不存在: {project_id}")))?;
    let result = apply_reverse_blueprint_records(&txn, &sources, draft).await?;
    txn.commit().await?;
    Ok(result)
}
