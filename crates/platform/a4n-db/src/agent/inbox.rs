use super::*;
use a4n_db_models::models::agent::inbox as inbox_model;
use sea_orm::ConnectionTrait;

pub async fn enqueue_inbox<C>(
    db: &C,
    input: AgentInboxInput,
) -> Result<AgentInboxRecord, AgentDbError>
where
    C: ConnectionTrait,
{
    if input.dedupe_key.trim().is_empty() {
        return Err(AgentDbError::InvalidArgument(
            "inbox dedupe_key 不能为空".into(),
        ));
    }
    let timestamp = now();
    let digest = source_text_hash(&input.content);
    let row = inbox_model::ActiveModel {
        thread_id: Set(input.thread_id),
        turn_id: Set(input.turn_id),
        run_id: Set(input.run_id),
        source_kind: Set(input.source_kind),
        source_thread_id: Set(input.source_thread_id),
        inbox_kind: Set(input.inbox_kind),
        delivery_mode: Set(input.delivery_mode),
        priority: Set(input.priority),
        dedupe_key: Set(input.dedupe_key.clone()),
        content_sha256: Set(digest.clone()),
        content: Set(input.content),
        payload_json: Set(input.payload_json),
        status: Set("pending".to_string()),
        available_at: Set(input.available_at.unwrap_or(timestamp)),
        claim_token: Set(None),
        claim_expires_at: Set(None),
        created_at: Set(timestamp),
        claimed_at: Set(None),
        consumed_at: Set(None),
        ..Default::default()
    };
    inbox_model::Entity::insert(row)
        .on_conflict(
            OnConflict::columns([
                inbox_model::Column::ThreadId,
                inbox_model::Column::DedupeKey,
            ])
            .do_nothing()
            .to_owned(),
        )
        .do_nothing()
        .exec_without_returning(db)
        .await?;
    let existing = inbox_model::Entity::find()
        .filter(inbox_model::Column::ThreadId.eq(input.thread_id))
        .filter(inbox_model::Column::DedupeKey.eq(&input.dedupe_key))
        .one(db)
        .await?
        .ok_or_else(|| {
            AgentDbError::NotFound(format!(
                "inbox 插入或幂等冲突后无法重读: thread={}, dedupe_key={}",
                input.thread_id, input.dedupe_key
            ))
        })?;
    if existing.content_sha256 != digest {
        return Err(AgentDbError::Conflict(format!(
            "inbox dedupe_key 已用于不同内容: {}",
            input.dedupe_key
        )));
    }
    Ok(existing.into())
}

#[cfg(feature = "agent-storage")]
mod worker;
#[cfg(feature = "agent-storage")]
pub use worker::{
    claim_inbox, consume_inbox, consume_inbox_with_message, release_inbox_claim, supersede_inbox,
};
