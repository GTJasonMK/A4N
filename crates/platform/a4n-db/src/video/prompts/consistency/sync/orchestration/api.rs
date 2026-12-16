use super::{application::apply_prepared_prompt_sync, preparation::prepare_prompt_sync};
use a4n_db_models::models::chapter::chapter_video_prompt;
use sea_orm::DatabaseTransaction;
#[cfg(test)]
use sea_orm::{ConnectionTrait, TransactionTrait};

use crate::video::VideoDbError;
use a4n_domain::video_prompt::ChapterVideoPromptSyncDraft;
use a4n_domain::video_prompt::ChapterVideoPromptSyncPolicy;

#[cfg(test)]
pub async fn sync_chapter_video_prompts_with_generation_runs<C>(
    db: &C,
    chapter_id: i64,
    drafts: Vec<ChapterVideoPromptSyncDraft>,
    policy: ChapterVideoPromptSyncPolicy,
) -> Result<Vec<chapter_video_prompt::Model>, VideoDbError>
where
    C: ConnectionTrait + TransactionTrait,
{
    let Some(draft) = drafts.first() else {
        return Ok(Vec::new());
    };
    let project_id = draft.fields.project_id;
    let txn = db.begin().await.map_err(VideoDbError::Database)?;
    let rows =
        sync_chapter_video_prompts_in_transaction(&txn, project_id, chapter_id, drafts, policy)
            .await?;
    txn.commit().await.map_err(VideoDbError::Database)?;
    Ok(rows)
}

pub(crate) async fn sync_chapter_video_prompts_in_transaction(
    txn: &DatabaseTransaction,
    project_id: i64,
    chapter_id: i64,
    drafts: Vec<ChapterVideoPromptSyncDraft>,
    policy: ChapterVideoPromptSyncPolicy,
) -> Result<Vec<chapter_video_prompt::Model>, VideoDbError> {
    if drafts.is_empty() {
        return Ok(Vec::new());
    }
    let prepared = prepare_prompt_sync(txn, project_id, chapter_id, drafts, &policy).await?;
    apply_prepared_prompt_sync(txn, prepared).await
}
