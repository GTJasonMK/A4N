use super::*;
use a4n_db_models::models::generation::{generation_start_request, generation_task_checkpoint};
use a4n_domain::{agent::AgentWorkflowOrigin, generation::GenerationTaskCheckpointRecord};

pub async fn bind_owned_generation<F>(
    db: &impl crate::DbExecutor,
    origin: &AgentWorkflowOrigin,
    task_id: &str,
    attempt: u32,
    validate_start: F,
) -> Result<(), AgentDbError>
where
    F: FnOnce(
        &AgentExecutionRecord,
        &GenerationTaskCheckpointRecord,
    ) -> Result<String, AgentDbError>,
{
    let identity = run_by_id(db, origin.run_id)
        .await?
        .ok_or_else(|| AgentDbError::NotFound("Agent Run 不存在".into()))?;
    let tx = db.begin().await?;
    lock_threads_on(&tx, [identity.thread_id]).await?;
    let owner = lock_runs_on(&tx, [origin.run_id]).await?.remove(0);
    validate_live_run_lease(&owner, &origin.lease_token, now())?;
    generation::ensure_owner_active(&tx, &owner).await?;
    let thread = thread::Entity::find_by_id(owner.thread_id)
        .one(&tx)
        .await?
        .ok_or_else(|| AgentDbError::NotFound("Agent thread 不存在".into()))?;
    let task = generation_task_checkpoint::Entity::find_by_id(task_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or_else(|| AgentDbError::NotFound("Generation task 不存在".into()))?;
    if task.initiator_package_id.as_deref() != Some("agent")
        || u32::try_from(task.attempt).ok() != Some(attempt)
        || task.requested_by_user_id != thread.owner_user_id
        || thread
            .project_id
            .is_some_and(|project| task.project_id != Some(project))
    {
        return Err(AgentDbError::Conflict(
            "Generation 来源、attempt 或用户与 Agent 不一致".into(),
        ));
    }
    let execution = execution::Entity::find_by_id(origin.execution_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or_else(|| AgentDbError::NotFound("Agent 启动 Execution 不存在".into()))?;
    if execution.run_id != owner.id
        || execution.status != "running"
        || execution.execution_kind != "tool_call"
    {
        return Err(AgentDbError::Conflict(
            "Generation 缺少当前 Agent 的运行中启动执行".into(),
        ));
    }
    let turn = turn::Entity::find_by_id(owner.turn_id)
        .one(&tx)
        .await?
        .ok_or_else(|| AgentDbError::NotFound("Agent turn 不存在".into()))?;
    match turn.execution_mode.as_str() {
        "autonomous" => {}
        "review_writes" => {
            let approved = approval::Entity::find()
                .filter(approval::Column::ThreadId.eq(owner.thread_id))
                .filter(approval::Column::RunId.eq(owner.id))
                .filter(approval::Column::ExecutionId.eq(execution.id))
                .filter(approval::Column::Status.is_in(["approved", "consumed"]))
                .one(&tx)
                .await?
                .is_some();
            if !approved {
                return Err(AgentDbError::Conflict("Generation 启动尚未获得审批".into()));
            }
        }
        _ => {
            return Err(AgentDbError::Conflict(
                "当前 Agent 模式不允许启动生成任务".into(),
            ));
        }
    }
    let task_record = crate::generation::generation_task_checkpoint_record(task.clone());
    let request_id = validate_start(&execution.clone().into(), &task_record)?;
    let mut preconditions = execution
        .resource_preconditions_json
        .clone()
        .unwrap_or_else(|| json!({}));
    let preconditions = preconditions
        .as_object_mut()
        .ok_or_else(|| AgentDbError::Conflict("Agent 执行前置条件不是对象".into()))?;
    if let Some(bound) = preconditions.get("generation_task_id") {
        if bound == &json!(task_id)
            && preconditions.get("generation_attempt") == Some(&json!(attempt))
        {
            tx.commit().await?;
            return Ok(());
        }
        return Err(AgentDbError::Conflict(
            "Agent 启动执行已绑定其他生成任务".into(),
        ));
    }
    if task.status != "reserved" || task.completed_at.is_some() {
        return Err(AgentDbError::Conflict("只能绑定尚未派发的生成任务".into()));
    }
    let request_id = uuid::Uuid::parse_str(&request_id)
        .map_err(|_| AgentDbError::InvalidArgument("生成 start_request_id 无效".into()))?;
    let mapping = generation_start_request::Entity::find_by_id((thread.owner_user_id, request_id))
        .one(&tx)
        .await?
        .ok_or_else(|| AgentDbError::Conflict("生成 start request 映射丢失".into()))?;
    if mapping.task_id != task_id
        || generation::generation_owner(&tx, task_id, attempt)
            .await?
            .is_some()
    {
        return Err(AgentDbError::Conflict(
            "生成任务与启动请求不一致或已有 Agent owner".into(),
        ));
    }
    preconditions.insert("generation_task_id".into(), json!(task_id));
    preconditions.insert("generation_attempt".into(), json!(attempt));
    let preconditions = Value::Object(preconditions.clone());
    let mut active: execution::ActiveModel = execution.into();
    active.resource_preconditions_json = Set(Some(preconditions));
    active.updated_at = Set(now());
    active.update(&tx).await?;
    tx.commit().await?;
    Ok(())
}
