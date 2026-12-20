use super::*;
use a4n_error::AppError;
use sea_orm::{ConnectionTrait, Statement};

pub async fn validate_llm_call_output<T>(
    db: &impl crate::DbExecutor,
    workflow_run_id: i64,
    call_key: &str,
    input_fingerprint_json: &serde_json::Value,
    output: Result<T, AppError>,
) -> Result<T, AppError> {
    let error = match output {
        Ok(output) => return Ok(output),
        Err(error) => error,
    };
    if let Err(rejection_error) = reject_completed_llm_call_checkpoint(
        db,
        workflow_run_id,
        call_key,
        input_fingerprint_json,
        &error.to_string(),
    )
    .await
    {
        return Err(AppError::InvalidState {
            current: format!("{error}；撤销无效调用断点失败：{rejection_error}"),
            operation: format!("校验 LLM 调用 {call_key}"),
        });
    }
    Err(error)
}

#[derive(Debug, Clone)]
pub struct CompletedLlmCallCheckpoint {
    pub parsed_output: Value,
    pub response_content: String,
    pub usage: Option<Value>,
    pub finish_reason: Option<String>,
    pub artifacts_json: Option<Value>,
}

#[derive(Debug, Clone)]
pub struct CompletedLlmCallCheckpointInput {
    pub workflow_run_id: i64,
    pub call_key: String,
    pub call_order: i32,
    pub input_fingerprint_json: Value,
    pub checkpoint: CompletedLlmCallCheckpoint,
}

pub async fn recent_custom_outputs(
    db: &crate::DbHandle,
    project_id: i64,
) -> Result<Vec<Value>, WorkflowReadError> {
    let rows = db.connection().query_all(Statement::from_sql_and_values(
        sea_orm::DatabaseBackend::Postgres,
        "SELECT c.workflow_run_id, c.step_key, c.artifacts_json->'custom_output'->'model_output' AS output FROM workflow_checkpoint c JOIN workflow_run w ON w.id = c.workflow_run_id WHERE w.project_id = $1 AND c.status = $2 AND c.artifacts_json->'custom_output' IS NOT NULL ORDER BY c.updated_at DESC, c.id DESC LIMIT 20",
        [project_id.into(), WORKFLOW_STATUS_COMPLETED.into()],
    )).await.map_err(WorkflowReadError::Database)?;
    rows.into_iter().map(|row| {
        Ok(json!({
            "workflow_run_id": row.try_get::<i64>("", "workflow_run_id").map_err(WorkflowReadError::Database)?,
            "call_key": row.try_get::<String>("", "step_key").map_err(WorkflowReadError::Database)?,
            "output": row.try_get::<Value>("", "output").map_err(WorkflowReadError::Database)?,
        }))
    }).collect()
}

pub fn llm_call_checkpoint_fingerprint_sha256(
    value: &Value,
) -> Result<String, WorkflowCheckpointContractError> {
    crate::generation::generation_checkpoint_fingerprint_sha256(value)
        .map_err(WorkflowCheckpointContractError::Serialization)
}

pub fn required_llm_call_workflow_run_id(
    workflow_run_id: Option<i64>,
    call_key: &str,
) -> Result<i64, WorkflowCheckpointContractError> {
    workflow_run_id.ok_or_else(|| {
        WorkflowCheckpointContractError::Invalid(format!(
            "执行 LLM 调用 {call_key} 需要 workflow_run_id"
        ))
    })
}

fn completed_llm_call_checkpoint_from_json(
    checkpoint_json: Value,
    artifacts_json: Option<Value>,
    call_key: &str,
) -> Result<CompletedLlmCallCheckpoint, WorkflowCheckpointContractError> {
    let mut object = match checkpoint_json {
        Value::Object(object) => object,
        _ => {
            return Err(WorkflowCheckpointContractError::Invalid(format!(
                "{call_key} LLM 调用断点必须是对象"
            )));
        }
    };
    const FIELDS: [&str; 4] = [
        "parsed_output",
        "response_content",
        "usage",
        "finish_reason",
    ];
    for field in FIELDS {
        if !object.contains_key(field) {
            return Err(WorkflowCheckpointContractError::Invalid(format!(
                "{call_key} LLM 调用断点缺少必需字段 {field}"
            )));
        }
    }
    if let Some(field) = object
        .keys()
        .find(|field| !FIELDS.contains(&field.as_str()))
    {
        return Err(WorkflowCheckpointContractError::Invalid(format!(
            "{call_key} LLM 调用断点包含未知字段 {field}"
        )));
    }
    let parsed_output = object.remove("parsed_output").ok_or_else(|| {
        WorkflowCheckpointContractError::Invalid(format!(
            "{call_key} LLM 调用断点缺少必需字段 parsed_output"
        ))
    })?;
    if parsed_output.is_null() {
        return Err(WorkflowCheckpointContractError::Invalid(format!(
            "{call_key} LLM 调用断点 parsed_output 不能为 null"
        )));
    }
    let response_content = match object.remove("response_content") {
        Some(Value::String(value)) => value,
        _ => {
            return Err(WorkflowCheckpointContractError::Invalid(format!(
                "{call_key} LLM 调用断点 response_content 必须是字符串"
            )));
        }
    };
    if response_content.trim().is_empty() {
        return Err(WorkflowCheckpointContractError::Invalid(format!(
            "{call_key} LLM 调用断点 response_content 不能为空"
        )));
    }
    let usage = match object.remove("usage") {
        Some(Value::Null) => None,
        Some(value) => Some(value),
        None => {
            return Err(WorkflowCheckpointContractError::Invalid(format!(
                "{call_key} LLM 调用断点缺少必需字段 usage"
            )));
        }
    };
    let finish_reason = match object.remove("finish_reason") {
        Some(Value::Null) => None,
        Some(Value::String(value)) => Some(value),
        _ => {
            return Err(WorkflowCheckpointContractError::Invalid(format!(
                "{call_key} LLM 调用断点 finish_reason 必须是字符串或 null"
            )));
        }
    };
    // 已有断点允许未记录结束元数据；显式值仍须表示正常完成。
    if let Some(reason) = finish_reason.as_deref() {
        a4n_domain::llm::validate_finish_reason(Some(reason)).map_err(|error| {
            WorkflowCheckpointContractError::Invalid(format!(
                "{call_key} LLM 调用断点无效: {error}"
            ))
        })?;
    }
    Ok(CompletedLlmCallCheckpoint {
        parsed_output,
        response_content,
        usage,
        finish_reason,
        artifacts_json,
    })
}

pub(in crate::workflow) fn validate_completed_llm_call_checkpoint_json(
    checkpoint_json: &Value,
    call_key: &str,
) -> Result<(), WorkflowCheckpointContractError> {
    completed_llm_call_checkpoint_from_json(checkpoint_json.clone(), None, call_key).map(drop)
}

pub fn completed_llm_call_checkpoint_from_model(
    checkpoint: &workflow_checkpoint::Model,
    call_key: &str,
) -> Result<CompletedLlmCallCheckpoint, WorkflowCheckpointContractError> {
    completed_llm_call_checkpoint_from_fields(
        checkpoint.checkpoint_json.as_ref(),
        checkpoint.artifacts_json.as_ref(),
        call_key,
    )
}

pub fn timing_compatible_llm_call_checkpoint_from_fields(
    checkpoint_json: Option<&Value>,
    artifacts_json: Option<&Value>,
    call_key: &str,
) -> Result<CompletedLlmCallCheckpoint, WorkflowCheckpointContractError> {
    if let (Some(checkpoint), Some(artifacts)) =
        (checkpoint_json, timing_upgrade_artifacts(artifacts_json))
    {
        a4n_domain::shooting_script::compat::checkpoint::validate_checkpoint_upgrade(
            checkpoint, artifacts,
        )
        .map_err(WorkflowCheckpointContractError::Invalid)?;
    }
    decode_llm_call_checkpoint(checkpoint_json, artifacts_json, call_key)
}

fn timing_upgrade_artifacts(artifacts: Option<&Value>) -> Option<&Value> {
    artifacts.filter(|artifacts| {
        artifacts
            .get(a4n_domain::shooting_script::compat::checkpoint::TIMING_UPGRADE_KEY)
            .is_some()
    })
}

fn decode_llm_call_checkpoint(
    checkpoint_json: Option<&Value>,
    artifacts_json: Option<&Value>,
    call_key: &str,
) -> Result<CompletedLlmCallCheckpoint, WorkflowCheckpointContractError> {
    let checkpoint_json = checkpoint_json.cloned().ok_or_else(|| {
        WorkflowCheckpointContractError::Invalid(format!(
            "{call_key} LLM 调用断点缺少 checkpoint_json"
        ))
    })?;
    completed_llm_call_checkpoint_from_json(checkpoint_json, artifacts_json.cloned(), call_key)
}

pub async fn load_timing_compatible_llm_call_checkpoint(
    db: &crate::DbHandle,
    workflow_run_id: i64,
    call_key: &str,
    input_fingerprint_json: &Value,
) -> Result<Option<CompletedLlmCallCheckpoint>, WorkflowReadError> {
    load_llm_call_checkpoint(
        db,
        workflow_run_id,
        call_key,
        input_fingerprint_json,
        timing_compatible_llm_call_checkpoint_from_fields,
    )
    .await
}

pub async fn load_completed_llm_call_checkpoint(
    db: &crate::DbHandle,
    workflow_run_id: i64,
    call_key: &str,
    input_fingerprint_json: &Value,
) -> Result<Option<CompletedLlmCallCheckpoint>, WorkflowReadError> {
    load_llm_call_checkpoint(
        db,
        workflow_run_id,
        call_key,
        input_fingerprint_json,
        completed_llm_call_checkpoint_from_fields,
    )
    .await
}

pub fn completed_llm_call_checkpoint_from_fields(
    checkpoint: Option<&Value>,
    artifacts: Option<&Value>,
    call_key: &str,
) -> Result<CompletedLlmCallCheckpoint, WorkflowCheckpointContractError> {
    if timing_upgrade_artifacts(artifacts).is_some() {
        return Err(WorkflowCheckpointContractError::Invalid(format!(
            "{call_key} 普通 LLM 断点含有拍摄剧本升级回执"
        )));
    }
    decode_llm_call_checkpoint(checkpoint, artifacts, call_key)
}

async fn load_llm_call_checkpoint(
    db: &crate::DbHandle,
    workflow_run_id: i64,
    call_key: &str,
    input_fingerprint_json: &Value,
    decode: fn(
        Option<&Value>,
        Option<&Value>,
        &str,
    ) -> Result<CompletedLlmCallCheckpoint, WorkflowCheckpointContractError>,
) -> Result<Option<CompletedLlmCallCheckpoint>, WorkflowReadError> {
    let input_fingerprint_sha256 =
        llm_call_checkpoint_fingerprint_sha256(input_fingerprint_json)
            .map_err(|error| WorkflowReadError::InvalidData(error.to_string()))?;
    let checkpoint = completed_workflow_checkpoint_by_fingerprint(
        db,
        workflow_run_id,
        call_key,
        &input_fingerprint_sha256,
    )
    .await?;
    checkpoint
        .map(|checkpoint| {
            decode(
                checkpoint.checkpoint_json.as_ref(),
                checkpoint.artifacts_json.as_ref(),
                call_key,
            )
        })
        .transpose()
        .map_err(|error| WorkflowReadError::InvalidData(error.to_string()))
}

pub async fn reject_completed_llm_call_checkpoint(
    db: &impl crate::DbExecutor,
    workflow_run_id: i64,
    call_key: &str,
    input_fingerprint_json: &Value,
    error_message: &str,
) -> Result<(), WorkflowWriteError> {
    validate_positive_i64(workflow_run_id, "workflow_run_id")?;
    let call_key = required_text(call_key.to_string(), "call_key")?;
    let fingerprint = llm_call_checkpoint_fingerprint_sha256(input_fingerprint_json)
        .map_err(|error| WorkflowWriteError::InvalidData(error.to_string()))?;
    let tx = db.begin().await.map_err(WorkflowWriteError::Database)?;
    let run = runs::locked_workflow_run_by_id(&tx, workflow_run_id).await?;
    runs::ensure_workflow_write_open(&run.status, "拒绝无效 LLM 调用断点")?;
    // 保留原请求指纹和响应用于诊断；只撤销本次复核失败的调用完成状态。
    workflow_checkpoint::Entity::update_many()
        .col_expr(
            workflow_checkpoint::Column::Status,
            sea_orm::sea_query::Expr::value(WORKFLOW_STATUS_FAILED),
        )
        .col_expr(
            workflow_checkpoint::Column::ErrorMessage,
            sea_orm::sea_query::Expr::value(error_message),
        )
        .col_expr(
            workflow_checkpoint::Column::CompletedAt,
            sea_orm::sea_query::Expr::value(None::<chrono::NaiveDateTime>),
        )
        .col_expr(
            workflow_checkpoint::Column::UpdatedAt,
            sea_orm::sea_query::Expr::value(Utc::now().naive_utc()),
        )
        .filter(workflow_checkpoint::Column::WorkflowRunId.eq(workflow_run_id))
        .filter(workflow_checkpoint::Column::StepKey.eq(call_key))
        .filter(workflow_checkpoint::Column::InputFingerprintSha256.eq(fingerprint))
        .filter(workflow_checkpoint::Column::Status.eq(WORKFLOW_STATUS_COMPLETED))
        .exec(&tx)
        .await
        .map_err(WorkflowWriteError::Database)?;
    tx.commit().await.map_err(WorkflowWriteError::Database)
}

pub(super) async fn inherit_completed_llm_call_checkpoints<C: sea_orm::ConnectionTrait>(
    tx: &C,
    source_run_id: i64,
    target_run_id: i64,
) -> Result<(), WorkflowWriteError> {
    let checkpoints = workflow_checkpoint::Entity::find()
        .filter(workflow_checkpoint::Column::WorkflowRunId.eq(source_run_id))
        .filter(workflow_checkpoint::Column::Status.eq(WORKFLOW_STATUS_COMPLETED))
        .order_by_asc(workflow_checkpoint::Column::StepOrder)
        .order_by_asc(workflow_checkpoint::Column::Id)
        .all(tx)
        .await
        .map_err(WorkflowWriteError::Database)?;
    for checkpoint in checkpoints {
        let Some(value) = checkpoint.checkpoint_json.as_ref() else {
            continue;
        };
        // response_content 属于 LLM 调用断点合同，不继承业务写入或其他阶段的完成标记。
        if value.get("response_content").is_none() {
            continue;
        }
        validate_completed_llm_call_checkpoint_json(value, &checkpoint.step_key)
            .map_err(|error| WorkflowWriteError::InvalidData(error.to_string()))?;
        let mut fingerprint = checkpoint.input_fingerprint_json.clone().ok_or_else(|| {
            WorkflowWriteError::InvalidData(format!(
                "{} LLM 调用断点缺少输入指纹",
                checkpoint.step_key
            ))
        })?;
        let source_hash = llm_call_checkpoint_fingerprint_sha256(&fingerprint)
            .map_err(|error| WorkflowWriteError::InvalidData(error.to_string()))?;
        if checkpoint.input_fingerprint_sha256.as_deref() != Some(source_hash.as_str()) {
            return Err(WorkflowWriteError::InvalidData(format!(
                "{} LLM 调用断点输入指纹与摘要不一致",
                checkpoint.step_key
            )));
        }
        retarget_call_fingerprint(&mut fingerprint, source_run_id, target_run_id);
        let fingerprint_hash = llm_call_checkpoint_fingerprint_sha256(&fingerprint)
            .map_err(|error| WorkflowWriteError::InvalidData(error.to_string()))?;
        upsert_workflow_checkpoint_in_transaction(
            tx,
            UpsertWorkflowCheckpointInput {
                workflow_run_id: target_run_id,
                step_key: checkpoint.step_key,
                step_order: checkpoint.step_order,
                status: WORKFLOW_STATUS_COMPLETED.to_string(),
                input_fingerprint_sha256: Some(fingerprint_hash),
                input_fingerprint_json: Some(fingerprint),
                checkpoint_json: checkpoint.checkpoint_json,
                artifacts_json: checkpoint.artifacts_json,
                generation_run_ids_json: checkpoint.generation_run_ids_json,
                error_message: None,
                completed: true,
            },
        )
        .await?;
    }
    Ok(())
}

fn retarget_call_fingerprint(value: &mut Value, source_run_id: i64, target_run_id: i64) {
    match value {
        Value::Object(object) => {
            if object.get("messages").is_some_and(Value::is_array)
                && object.contains_key("trace_context")
            {
                // Only diagnostic ownership follows the new run. Provider messages
                // and tool arguments remain the exact inputs of the saved call.
                if let Some(trace) = object
                    .get_mut("trace_context")
                    .and_then(Value::as_object_mut)
                    && trace.get("workflow_run_id").and_then(Value::as_i64) == Some(source_run_id)
                {
                    trace.insert("workflow_run_id".into(), json!(target_run_id));
                }
                return;
            }
            for (key, child) in object {
                if key != "messages" {
                    retarget_call_fingerprint(child, source_run_id, target_run_id);
                }
            }
        }
        Value::Array(values) => {
            for child in values {
                retarget_call_fingerprint(child, source_run_id, target_run_id);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoint_readers_reject_invalid_or_out_of_scope_upgrade_receipts() {
        let checkpoint = json!({"parsed_output": {}, "response_content": "{}", "usage": null, "finish_reason": "stop"});
        timing_compatible_llm_call_checkpoint_from_fields(
            Some(&checkpoint),
            None,
            "video_segment_plan.shot.1",
        )
        .unwrap();
        let receipt = json!({"shooting_timing_v2": {"version": 999}});
        let error = timing_compatible_llm_call_checkpoint_from_fields(
            Some(&checkpoint),
            Some(&receipt),
            "video_segment_plan.shot.1",
        )
        .unwrap_err();
        assert!(error.to_string().contains("不支持的剧本断点升级回执版本"));
        let error = completed_llm_call_checkpoint_from_fields(
            Some(&checkpoint),
            Some(&receipt),
            "manga_prompt_optimization:1",
        )
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("普通 LLM 断点含有拍摄剧本升级回执")
        );
    }

    #[test]
    fn inherited_fingerprint_changes_only_request_trace_ownership() {
        let messages = json!([{"role": "assistant", "tool_calls": [{"arguments": {"trace_context": {"workflow_run_id": 7}}}]}]);
        let mut value = json!({"request": {"messages": messages, "trace_context": {"workflow_run_id": 7}}, "source": {"workflow_run_id": 7}});
        retarget_call_fingerprint(&mut value, 7, 8);
        assert_eq!(value["request"]["trace_context"]["workflow_run_id"], 8);
        assert_eq!(value["request"]["messages"], messages);
        assert_eq!(value["source"]["workflow_run_id"], 7);
    }
}

pub async fn save_completed_llm_call_checkpoint(
    db: &crate::DbHandle,
    input: CompletedLlmCallCheckpointInput,
) -> Result<(), WorkflowWriteError> {
    let CompletedLlmCallCheckpoint {
        parsed_output,
        response_content,
        usage,
        finish_reason,
        mut artifacts_json,
    } = input.checkpoint;
    let checkpoint_json = json!({
        "parsed_output": parsed_output,
        "response_content": response_content,
        "usage": usage,
        "finish_reason": finish_reason,
    });
    validate_completed_llm_call_checkpoint_json(&checkpoint_json, &input.call_key)
        .map_err(|error| WorkflowWriteError::InvalidArgument(error.to_string()))?;
    let input_fingerprint_sha256 =
        llm_call_checkpoint_fingerprint_sha256(&input.input_fingerprint_json)
            .map_err(|error| WorkflowWriteError::InvalidData(error.to_string()))?;
    let tx = crate::DbExecutor::begin_db_transaction(db.connection())
        .await
        .map_err(WorkflowWriteError::Database)?;
    if let Some(document) = artifacts_json
        .as_mut()
        .and_then(Value::as_object_mut)
        .and_then(|artifacts| artifacts.remove("content_document"))
    {
        let document = serde_json::from_value(document)
            .map_err(|error| WorkflowWriteError::InvalidData(error.to_string()))?;
        if let Some(id) = crate::content::save_call_document(
            &tx,
            input.workflow_run_id,
            &input.call_key,
            &input_fingerprint_sha256,
            &input.input_fingerprint_json,
            &document,
        )
        .await
        .map_err(WorkflowWriteError::Database)?
        {
            artifacts_json
                .as_mut()
                .and_then(Value::as_object_mut)
                .expect("artifact object checked")
                .insert("content_document_id".into(), json!(id));
        }
    }
    upsert_workflow_checkpoint_in_transaction(
        &tx,
        UpsertWorkflowCheckpointInput {
            workflow_run_id: input.workflow_run_id,
            step_key: input.call_key,
            step_order: input.call_order,
            status: WORKFLOW_STATUS_COMPLETED.to_string(),
            input_fingerprint_sha256: Some(input_fingerprint_sha256),
            input_fingerprint_json: Some(input.input_fingerprint_json),
            checkpoint_json: Some(checkpoint_json),
            artifacts_json,
            generation_run_ids_json: None,
            error_message: None,
            completed: true,
        },
    )
    .await?;
    tx.commit().await.map_err(WorkflowWriteError::Database)?;
    Ok(())
}
