use super::*;
use sea_orm::ConnectionTrait;

pub(crate) async fn append_message_on<C>(
    db: &C,
    input: AgentMessageInput,
) -> Result<message::Model, AgentDbError>
where
    C: ConnectionTrait,
{
    validate_message_status(&input.status)?;
    // OpenAI-compatible tool-call turns commonly carry an empty assistant
    // content; the durable payload is the tool_calls array in that case.
    let tool_call_decision = input.role == "assistant"
        && input
            .payload_json
            .as_ref()
            .and_then(|payload| payload.get("tool_calls"))
            .and_then(Value::as_array)
            .is_some_and(|calls| !calls.is_empty());
    if input.content.trim().is_empty()
        && !tool_call_decision
        && !(input.role == "assistant" && input.status == "streaming")
    {
        return Err(AgentDbError::InvalidArgument("Agent 消息不能为空".into()));
    }
    let digest = source_text_hash(&input.content);
    if let Some(client_id) = input.client_message_id.as_deref()
        && let Some(existing) = message::Entity::find()
            .filter(message::Column::ThreadId.eq(input.thread_id))
            .filter(message::Column::ClientMessageId.eq(client_id))
            .one(db)
            .await?
    {
        if existing.content_sha256 != digest || existing.role != input.role {
            return Err(AgentDbError::Conflict(format!(
                "client_message_id 已用于不同消息: {}",
                client_id
            )));
        }
        return Ok(existing);
    }
    let timestamp = now();
    let active = message::ActiveModel {
        thread_id: Set(input.thread_id),
        turn_id: Set(input.turn_id),
        run_id: Set(input.run_id),
        role: Set(input.role),
        sender_kind: Set(input.sender_kind),
        sender_thread_id: Set(input.sender_thread_id),
        client_message_id: Set(input.client_message_id.clone()),
        content_sha256: Set(digest.clone()),
        content: Set(input.content),
        status: Set(input.status),
        payload_json: Set(input.payload_json),
        created_at: Set(timestamp),
        updated_at: Set(timestamp),
        ..Default::default()
    };
    let Some(client_id) = input.client_message_id else {
        return active.insert(db).await.map_err(AgentDbError::from);
    };
    message::Entity::insert(active)
        .on_conflict(
            OnConflict::columns([message::Column::ThreadId, message::Column::ClientMessageId])
                .do_nothing()
                .to_owned(),
        )
        .do_nothing()
        .exec_without_returning(db)
        .await?;
    let existing = message::Entity::find()
        .filter(message::Column::ThreadId.eq(input.thread_id))
        .filter(message::Column::ClientMessageId.eq(&client_id))
        .one(db)
        .await?
        .ok_or_else(|| {
            AgentDbError::NotFound(format!(
                "消息插入或幂等冲突后无法重读: thread={}, client_message_id={client_id}",
                input.thread_id
            ))
        })?;
    if existing.content_sha256 != digest {
        return Err(AgentDbError::Conflict(format!(
            "client_message_id 已用于不同消息: {client_id}"
        )));
    }
    Ok(existing)
}

pub(crate) fn delegation_tool_call_id(
    execution: &execution::Model,
) -> Result<String, AgentDbError> {
    execution
        .execution_key
        .strip_prefix("tool-call:")
        .filter(|value| !value.trim().is_empty())
        .map(str::to_string)
        .ok_or_else(|| {
            AgentDbError::Conflict(format!(
                "Agent delegation execution 缺少可恢复的 tool_call_id: {}",
                execution.id
            ))
        })
}

pub(crate) async fn append_parent_delegation_tool_message_on<C>(
    db: &C,
    parent_run: &run::Model,
    child_run: &run::Model,
    delegation: &delegation::Model,
    parent_execution: &execution::Model,
    status: &str,
    result: Value,
) -> Result<message::Model, AgentDbError>
where
    C: ConnectionTrait,
{
    if parent_execution.run_id != parent_run.id
        || parent_execution.execution_kind != "delegation"
        || parent_execution.tool_name.as_deref() != Some("delegate")
    {
        return Err(AgentDbError::Conflict(format!(
            "Agent parent delegation execution 关联不一致: {}",
            parent_execution.id
        )));
    }
    let tool_call_id = delegation_tool_call_id(parent_execution)?;
    let payload = json!({
        "execution_id": parent_execution.id.to_string(),
        "tool": "delegate",
        "tool_call_id": tool_call_id,
        "delegation_id": delegation.id.to_string(),
        "child_run_id": child_run.id.to_string(),
        "status": status,
        "result": result,
    });
    // Keep the durable tool message content identical to the execution's
    // `result_json`.  A resumed parent may replay the succeeded execution via
    // the normal tool-observation path; matching content makes that replay
    // idempotent instead of colliding on `agent-tool:{execution_id}`.
    let content = serde_json::to_string(&result).map_err(|error| {
        AgentDbError::InvalidArgument(format!("无法序列化 delegation result: {error}"))
    })?;
    append_message_on(
        db,
        AgentMessageInput {
            thread_id: parent_run.thread_id,
            turn_id: Some(parent_run.turn_id),
            run_id: Some(parent_run.id),
            role: "tool".into(),
            sender_kind: "tool".into(),
            sender_thread_id: Some(child_run.thread_id),
            client_message_id: Some(format!("agent-tool:{}", parent_execution.id)),
            content,
            status: "complete".into(),
            payload_json: Some(payload),
        },
    )
    .await
}

pub(crate) async fn finish_parent_delegation_execution_on<C>(
    db: &C,
    parent_execution: execution::Model,
    status: &str,
    result_json: Value,
    result_summary: String,
    result_refs_json: Option<Value>,
    error_message: Option<String>,
    timestamp: NaiveDateTime,
) -> Result<execution::Model, AgentDbError>
where
    C: ConnectionTrait,
{
    if is_execution_terminal(&parent_execution.status) {
        if parent_execution.status == status {
            return Ok(parent_execution);
        }
        return Err(AgentDbError::Conflict(format!(
            "Agent parent delegation execution 已终止，不能从 {} 变为 {}: {}",
            parent_execution.status, status, parent_execution.id
        )));
    }
    if !matches!(
        parent_execution.status.as_str(),
        "prepared" | "awaiting_user" | "dispatching" | "running"
    ) {
        return Err(AgentDbError::Conflict(format!(
            "Agent parent delegation execution 不在可完成状态: {} ({})",
            parent_execution.id, parent_execution.status
        )));
    }
    let mut active: execution::ActiveModel = parent_execution.into();
    active.status = Set(status.to_string());
    active.result_json = Set(Some(result_json));
    active.result_summary = Set(Some(result_summary));
    active.result_refs_json = Set(result_refs_json);
    active.error_message = Set(error_message);
    active.updated_at = Set(timestamp);
    active.completed_at = Set(Some(timestamp));
    active.update(db).await.map_err(AgentDbError::from)
}

pub(crate) fn message_projection(row: &message::Model) -> Value {
    json!({
        "id": row.id.to_string(),
        "thread_id": row.thread_id.to_string(),
        "turn_id": row.turn_id.map(|id| id.to_string()),
        "run_id": row.run_id.map(|id| id.to_string()),
        "role": row.role,
        "status": row.status,
        "content": row.content,
        "source_kind": row.sender_kind,
        "source_id": row.sender_thread_id.map(|id| id.to_string()),
        "metadata": row.payload_json,
        "created_at": row.created_at.to_string(),
        "updated_at": row.updated_at.to_string(),
    })
}

pub(crate) async fn append_message_event_on<C: ConnectionTrait>(
    db: &C,
    row: &message::Model,
    kind: &str,
    status: &str,
) -> Result<event::Model, AgentDbError> {
    append_event_on(
        db,
        AgentEventInput {
            thread_id: row.thread_id,
            turn_id: row.turn_id,
            run_id: row.run_id,
            execution_id: None,
            delegation_id: None,
            message_id: Some(row.id),
            actor_kind: "agent".into(),
            actor_id: row.run_id.map(|id| id.to_string()),
            kind: kind.into(),
            status: status.into(),
            public_text: String::new(),
            payload_json: Some(json!({
                "message_id": row.id.to_string(),
                "message": message_projection(row),
            })),
        },
    )
    .await
}

pub(crate) async fn interrupt_streaming_messages_on<C: ConnectionTrait>(
    db: &C,
    run_ids: impl IntoIterator<Item = i64>,
    reason: Option<&str>,
) -> Result<(), AgentDbError> {
    let run_ids = run_ids.into_iter().collect::<Vec<_>>();
    if run_ids.is_empty() {
        return Ok(());
    }
    let rows = message::Entity::find()
        .filter(message::Column::RunId.is_in(run_ids))
        .filter(message::Column::Role.eq("assistant"))
        .filter(message::Column::Status.eq("streaming"))
        .lock_exclusive()
        .all(db)
        .await?;
    let timestamp = now();
    for row in rows {
        let mut payload = row.payload_json.clone().unwrap_or_else(|| json!({}));
        if let Value::Object(object) = &mut payload {
            object.insert(
                "interrupted_reason".into(),
                reason.map_or(Value::Null, |value| Value::String(value.to_string())),
            );
        }
        let mut active: message::ActiveModel = row.into();
        active.status = Set("interrupted".into());
        active.payload_json = Set(Some(payload));
        active.updated_at = Set(timestamp);
        let updated = active.update(db).await?;
        append_message_event_on(db, &updated, "message_interrupted", "interrupted").await?;
    }
    Ok(())
}

#[cfg(feature = "agent-storage")]
mod worker;
#[cfg(feature = "agent-storage")]
pub(crate) use worker::recover_child_delegation_on;
#[cfg(feature = "agent-storage")]
pub use worker::{
    append_message, append_message_for_run_lease,
    complete_assistant_streaming_message_for_run_lease,
    interrupt_assistant_streaming_message_for_run_lease, update_context_summary_for_run_lease,
    upsert_assistant_streaming_message_for_run_lease,
};
