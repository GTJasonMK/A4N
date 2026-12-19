use super::*;

pub(crate) async fn append_event_on<C>(
    db: &C,
    input: AgentEventInput,
) -> Result<event::Model, AgentDbError>
where
    C: ConnectionTrait,
{
    let thread_row = thread::Entity::find_by_id(input.thread_id)
        .lock_exclusive()
        .one(db)
        .await?
        .ok_or_else(|| {
            AgentDbError::NotFound(format!("Agent thread 不存在: {}", input.thread_id))
        })?;
    let sequence = thread_row
        .next_event_sequence
        .checked_add(1)
        .ok_or_else(|| AgentDbError::InvalidArgument("Agent event sequence 溢出".into()))?;
    let timestamp = now();
    let row = event::ActiveModel {
        thread_id: Set(input.thread_id),
        sequence: Set(sequence),
        turn_id: Set(input.turn_id),
        run_id: Set(input.run_id),
        execution_id: Set(input.execution_id),
        delegation_id: Set(input.delegation_id),
        message_id: Set(input.message_id),
        actor_kind: Set(input.actor_kind),
        actor_id: Set(input.actor_id),
        kind: Set(input.kind),
        status: Set(input.status),
        public_text: Set(input.public_text),
        payload_json: Set(input.payload_json),
        created_at: Set(timestamp),
        ..Default::default()
    }
    .insert(db)
    .await?;
    let mut active: thread::ActiveModel = thread_row.into();
    active.next_event_sequence = Set(sequence);
    active.updated_at = Set(timestamp);
    active.update(db).await?;
    Ok(row)
}

pub(crate) async fn append_run_event_on<C>(
    db: &C,
    run_row: &run::Model,
    kind: &str,
    status: &str,
    public_text: &str,
    execution_id: Option<i64>,
    delegation_id: Option<i64>,
    message_id: Option<i64>,
    payload_json: Option<Value>,
) -> Result<event::Model, AgentDbError>
where
    C: ConnectionTrait,
{
    append_event_on(
        db,
        AgentEventInput {
            thread_id: run_row.thread_id,
            turn_id: Some(run_row.turn_id),
            run_id: Some(run_row.id),
            execution_id,
            delegation_id,
            message_id,
            actor_kind: "agent".into(),
            actor_id: Some(run_row.id.to_string()),
            kind: kind.into(),
            status: status.into(),
            public_text: public_text.into(),
            payload_json,
        },
    )
    .await
}

#[cfg(feature = "agent-storage")]
mod worker;
#[cfg(feature = "agent-storage")]
pub(crate) use worker::create_turn_with_run_on;
#[cfg(feature = "agent-storage")]
pub use worker::{
    append_event, append_event_for_run_lease, create_turn_with_run, events_after,
    latest_events_by_thread,
};
