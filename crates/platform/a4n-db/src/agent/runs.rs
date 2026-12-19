use super::*;
use sea_orm::ConnectionTrait;

pub async fn active_runs_by_thread<C>(
    db: &C,
    thread_id: i64,
) -> Result<Vec<AgentRunRecord>, AgentDbError>
where
    C: ConnectionTrait,
{
    Ok(run::Entity::find()
        .filter(run::Column::ThreadId.eq(thread_id))
        .order_by_desc(run::Column::UpdatedAt)
        .order_by_desc(run::Column::Id)
        .all(db)
        .await
        .map_err(AgentDbError::from)?
        .into_iter()
        .filter(|row| is_run_active(&row.status))
        .map(AgentRunRecord::from)
        .collect())
}

pub(crate) async fn refresh_thread_status_on<C>(
    db: &C,
    thread_id: i64,
) -> Result<thread::Model, AgentDbError>
where
    C: ConnectionTrait,
{
    let thread_row = thread::Entity::find_by_id(thread_id)
        .lock_exclusive()
        .one(db)
        .await?
        .ok_or_else(|| AgentDbError::NotFound(format!("Agent thread 不存在: {thread_id}")))?;
    if thread_row.archived_at.is_some() || thread_row.status == "archived" {
        return Ok(thread_row);
    }
    let active_runs = active_runs_by_thread(db, thread_id).await?;
    if active_runs.len() > 1 {
        return Err(AgentDbError::Conflict(format!(
            "Agent thread 存在多个 active run: {thread_id}"
        )));
    }
    let status = projected_thread_status(active_runs.first())?;
    if thread_row.status == status {
        return Ok(thread_row);
    }
    let timestamp = now();
    let mut active: thread::ActiveModel = thread_row.into();
    active.status = Set(status.to_string());
    active.updated_at = Set(timestamp);
    let revision = active
        .revision
        .take()
        .ok_or_else(|| AgentDbError::InvalidArgument("Agent thread revision 未设置".into()))?;
    active.revision = Set(revision
        .checked_add(1)
        .ok_or_else(|| AgentDbError::InvalidArgument("Agent thread revision 溢出".into()))?);
    let updated = active.update(db).await.map_err(AgentDbError::from)?;
    Ok(updated)
}

pub(crate) async fn lock_threads_on<C>(
    db: &C,
    thread_ids: impl IntoIterator<Item = i64>,
) -> Result<(), AgentDbError>
where
    C: ConnectionTrait,
{
    let mut thread_ids = thread_ids.into_iter().collect::<Vec<_>>();
    thread_ids.sort_unstable();
    thread_ids.dedup();
    for thread_id in thread_ids {
        thread::Entity::find_by_id(thread_id)
            .lock_exclusive()
            .one(db)
            .await?
            .ok_or_else(|| AgentDbError::NotFound(format!("Agent thread 不存在: {thread_id}")))?;
    }
    Ok(())
}

pub(crate) async fn lock_runs_on<C>(
    db: &C,
    run_ids: impl IntoIterator<Item = i64>,
) -> Result<Vec<run::Model>, AgentDbError>
where
    C: ConnectionTrait,
{
    let mut run_ids = run_ids.into_iter().collect::<Vec<_>>();
    run_ids.sort_unstable();
    run_ids.dedup();
    let mut rows = Vec::with_capacity(run_ids.len());
    for run_id in run_ids {
        rows.push(
            run::Entity::find_by_id(run_id)
                .lock_exclusive()
                .one(db)
                .await?
                .ok_or_else(|| AgentDbError::NotFound(format!("Agent run 不存在: {run_id}")))?,
        );
    }
    Ok(rows)
}

pub(crate) async fn lock_turns_on<C>(
    db: &C,
    turn_ids: impl IntoIterator<Item = i64>,
) -> Result<Vec<turn::Model>, AgentDbError>
where
    C: ConnectionTrait,
{
    let mut turn_ids = turn_ids.into_iter().collect::<Vec<_>>();
    turn_ids.sort_unstable();
    turn_ids.dedup();
    let mut rows = Vec::with_capacity(turn_ids.len());
    for turn_id in turn_ids {
        rows.push(
            turn::Entity::find_by_id(turn_id)
                .lock_exclusive()
                .one(db)
                .await?
                .ok_or_else(|| AgentDbError::NotFound(format!("Agent turn 不存在: {turn_id}")))?,
        );
    }
    Ok(rows)
}

pub(crate) async fn lock_delegations_on<C>(
    db: &C,
    delegation_ids: impl IntoIterator<Item = i64>,
) -> Result<Vec<delegation::Model>, AgentDbError>
where
    C: ConnectionTrait,
{
    let mut delegation_ids = delegation_ids.into_iter().collect::<Vec<_>>();
    delegation_ids.sort_unstable();
    delegation_ids.dedup();
    let mut rows = Vec::with_capacity(delegation_ids.len());
    for delegation_id in delegation_ids {
        rows.push(
            delegation::Entity::find_by_id(delegation_id)
                .lock_exclusive()
                .one(db)
                .await?
                .ok_or_else(|| {
                    AgentDbError::NotFound(format!("Agent delegation 不存在: {delegation_id}"))
                })?,
        );
    }
    Ok(rows)
}

#[cfg(feature = "agent-storage")]
pub(crate) async fn update_run_state_on<C>(
    db: &C,
    run_id: i64,
    lease_token: Option<&str>,
    status: &str,
    waiting_reason: Option<&str>,
    error_message: Option<&str>,
) -> Result<run::Model, AgentDbError>
where
    C: ConnectionTrait,
{
    update_run_state_on_with_options(
        db,
        run_id,
        lease_token,
        status,
        waiting_reason,
        error_message,
        None,
        None,
    )
    .await
}

#[cfg(feature = "agent-storage")]
async fn update_run_state_on_with_options<C>(
    db: &C,
    run_id: i64,
    lease_token: Option<&str>,
    status: &str,
    waiting_reason: Option<&str>,
    error_message: Option<&str>,
    budget_json: Option<Value>,
    expected: Option<&AgentRunRecord>,
) -> Result<run::Model, AgentDbError>
where
    C: ConnectionTrait,
{
    validate_run_status(status)?;
    let row = run::Entity::find_by_id(run_id)
        .lock_exclusive()
        .one(db)
        .await?
        .ok_or_else(|| AgentDbError::NotFound(format!("Agent run 不存在: {run_id}")))?;
    if let Some(expected) = expected
        && (row.status != expected.status
            || row.waiting_reason != expected.waiting_reason
            || row.updated_at != expected.updated_at)
    {
        return Err(AgentDbError::Conflict(format!(
            "Agent run 状态已变化，拒绝应用过期控制请求: {run_id}"
        )));
    }
    if is_run_terminal(&row.status) && row.status != status {
        return Err(AgentDbError::Conflict(format!(
            "Agent run 已终止，不能从 {} 变为 {status}: {run_id}",
            row.status
        )));
    }
    if let Some(token) = lease_token {
        validate_live_run_lease(&row, token, now())?;
    }
    let terminal = is_run_terminal(status);
    let timestamp = now();
    let mut usage = row.usage_json.clone();
    if status != "paused"
        && let Some(usage) = usage.as_object_mut()
    {
        usage.remove("paused_by_run_id");
    }
    let mut active: run::ActiveModel = row.into();
    active.usage_json = Set(usage);
    if let Some(budget_json) = budget_json {
        active.budget_json = Set(budget_json);
    }
    active.status = Set(status.to_string());
    active.waiting_reason = Set(waiting_reason.map(str::to_string));
    active.last_error = Set(error_message.map(str::to_string));
    active.is_active = Set(!terminal);
    active.updated_at = Set(timestamp);
    if terminal {
        active.completed_at = Set(Some(timestamp));
        active.worker_id = Set(None);
        active.lease_token = Set(None);
        active.lease_expires_at = Set(None);
    } else {
        active.completed_at = Set(None);
        if matches!(status, "queued" | "waiting" | "pausing" | "paused") {
            active.worker_id = Set(None);
            active.lease_token = Set(None);
            active.lease_expires_at = Set(None);
        }
        if status == "queued" {
            active.next_attempt_at = Set(timestamp);
        }
    }
    let updated = active.update(db).await.map_err(AgentDbError::from)?;
    let lifecycle = match status {
        "queued" => Some(("run_queued", "queued", "Agent run 已排队")),
        "waiting" => Some(("run_waiting", "waiting", "Agent run 正在等待")),
        "completed" => Some(("run_completed", "completed", "Agent run 已完成")),
        "failed" => Some(("run_failed", "failed", "Agent run 执行失败")),
        "cancelled" => Some(("run_cancelled", "cancelled", "Agent run 已取消")),
        "recovery_required" => Some((
            "run_recovery_required",
            "recovery_required",
            "Agent run 需要显式恢复或对账",
        )),
        _ => None,
    };
    if let Some((kind, event_status, public_text)) = lifecycle {
        append_run_event_on(
            db,
            &updated,
            kind,
            event_status,
            public_text,
            None,
            None,
            None,
            (status == "waiting")
                .then(|| serde_json::json!({"waiting_reason": updated.waiting_reason.clone()})),
        )
        .await?;
    }
    Ok(updated)
}

#[cfg(feature = "agent-storage")]
mod worker;
#[cfg(feature = "agent-storage")]
pub use worker::{
    claim_editor_execution, claim_runnable_run, expire_editor_requests, fail_run_for_lease,
    finish_run_with_message, mark_turn_active_for_run_lease, recovery_required_for_lease,
    renew_run_lease, update_run_state, update_run_state_if_unchanged, update_run_state_with_budget,
    update_run_usage, wait_run_for_lease, wait_run_for_lease_with_request,
    wake_waiting_run_for_reason,
};
#[cfg(feature = "agent-storage")]
pub(crate) use worker::{complete_turn, consume_observed_user_inbox_on, requeue_for_new_input_on};
