use sea_orm::{ConnectionTrait, DbBackend, DbErr, Statement};
use serde_json::Value;

pub enum TrialAdmission {
    Start,
    Existing {
        status: String,
        result: Option<Value>,
    },
}

pub async fn admit_trial(
    db: &impl ConnectionTrait,
    user_id: i64,
    trial_id: &str,
    fingerprint: &str,
    prompt_name: &str,
    input: Value,
) -> Result<TrialAdmission, DbErr> {
    if user_id <= 0 || uuid::Uuid::parse_str(trial_id).is_err() {
        return Err(DbErr::Custom("提示词试跑需要有效的用户和 trial_id".into()));
    }
    let inserted = db.execute(Statement::from_sql_and_values(DbBackend::Postgres,
        "INSERT INTO prompt_trial (user_id, trial_id, input_sha256, prompt_name, input_json, status) VALUES ($1, $2, $3, $4, $5, 'preparing') ON CONFLICT (user_id, trial_id) DO NOTHING",
        [user_id.into(), trial_id.into(), fingerprint.into(), prompt_name.into(), input.into()])).await?.rows_affected();
    if inserted == 1 {
        return Ok(TrialAdmission::Start);
    }
    let row = db.query_one(Statement::from_sql_and_values(DbBackend::Postgres,
        "SELECT input_sha256, status, result_json FROM prompt_trial WHERE user_id = $1 AND trial_id = $2",
        [user_id.into(), trial_id.into()])).await?.ok_or_else(|| DbErr::Custom("提示词试跑记录不存在".into()))?;
    if row.try_get::<String>("", "input_sha256")? != fingerprint {
        return Err(DbErr::Custom(
            "trial_id 已用于不同输入，不能重复派发".into(),
        ));
    }
    Ok(TrialAdmission::Existing {
        status: row.try_get("", "status")?,
        result: row.try_get("", "result_json")?,
    })
}

pub async fn trial_history(
    db: &impl ConnectionTrait,
    user_id: i64,
    name: &str,
) -> Result<Vec<Value>, DbErr> {
    let rows = db.query_all(Statement::from_sql_and_values(DbBackend::Postgres,
        "SELECT trial_id, status, result_json FROM prompt_trial WHERE user_id = $1 AND prompt_name = $2 ORDER BY updated_at DESC LIMIT 20",
        [user_id.into(), name.into()])).await?;
    rows.into_iter().map(|row| {
        let result: Option<Value> = row.try_get("", "result_json")?;
        if let Some(result) = result { return Ok(result); }
        Ok(serde_json::json!({"trial_id":row.try_get::<String>("", "trial_id")?, "status":row.try_get::<String>("", "status")?,
            "preview":null,"response":null,"usage":null,"validation_error":null,"error":null}))
    }).collect()
}

pub async fn record_request(
    db: &impl ConnectionTrait,
    user_id: i64,
    trial_id: &str,
    request: Value,
    pending_result: Value,
) -> Result<(), DbErr> {
    let changed = db.execute(Statement::from_sql_and_values(DbBackend::Postgres,
        "UPDATE prompt_trial SET request_json = $3, result_json = $4, status = 'running', updated_at = now() WHERE user_id = $1 AND trial_id = $2 AND status = 'preparing'",
        [user_id.into(), trial_id.into(), request.into(), pending_result.into()])).await?.rows_affected();
    if changed != 1 {
        return Err(DbErr::Custom("提示词试跑状态已变化，未派发模型".into()));
    }
    Ok(())
}

/// Only Control invokes trials; after its restart an admitted request must never be resent implicitly.
pub async fn recover_interrupted_trials(db: &impl ConnectionTrait) -> Result<(), DbErr> {
    db.execute_unprepared("UPDATE prompt_trial SET
        result_json = jsonb_build_object('trial_id', trial_id, 'preview', null, 'response', null, 'usage', null, 'validation_error', null)
            || COALESCE(result_json, '{}'::jsonb)
            || jsonb_build_object('status', CASE WHEN status = 'running' THEN 'outcome_unknown' ELSE 'failed' END,
                'error', CASE WHEN status = 'running' THEN '试跑执行进程中断，模型可能已接收请求，结果未知；不会自动重新派发。'
                    ELSE '试跑在模型派发前中断；原始输入已保存。' END),
        status = CASE WHEN status = 'running' THEN 'outcome_unknown' ELSE 'failed' END, updated_at = now()
        WHERE status IN ('preparing', 'running')").await?;
    Ok(())
}

pub async fn finish_trial(
    db: &impl ConnectionTrait,
    user_id: i64,
    trial_id: &str,
    status: &str,
    result: Value,
) -> Result<(), DbErr> {
    if !["completed", "failed"].contains(&status) {
        return Err(DbErr::Custom("无效的试跑终态".into()));
    }
    let changed = db.execute(Statement::from_sql_and_values(DbBackend::Postgres,
        "UPDATE prompt_trial SET status = $3, result_json = $4, updated_at = now() WHERE user_id = $1 AND trial_id = $2 AND status IN ('preparing', 'running')",
        [user_id.into(), trial_id.into(), status.into(), result.into()])).await?.rows_affected();
    if changed != 1 {
        return Err(DbErr::Custom("提示词试跑终态已保存，拒绝覆盖".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn duplicate_trial_ids_reuse_the_saved_outcome_and_remain_user_scoped() {
        let db = a4n_migration::test_support::connect_test_database().await;
        a4n_test_support::database::ensure_test_user(&db, 1).await;
        a4n_test_support::database::ensure_test_user(&db, 2).await;
        let id = uuid::Uuid::new_v4().to_string();
        let fingerprint = "a".repeat(64);
        assert!(matches!(
            admit_trial(
                &db,
                1,
                &id,
                &fingerprint,
                "writing",
                json!({"input":"original"})
            )
            .await
            .unwrap(),
            TrialAdmission::Start
        ));
        assert!(
            matches!(admit_trial(&db, 1, &id, &fingerprint, "writing", json!({"input":"original"})).await.unwrap(), TrialAdmission::Existing { status, result: None } if status == "preparing")
        );
        record_request(
            &db,
            1,
            &id,
            json!({"messages":[{"role":"user","content":"original"}]}),
            json!({"status":"running"}),
        )
        .await
        .unwrap();
        let result = json!({"trial_id":id,"status":"completed","response":"saved output"});
        finish_trial(&db, 1, &id, "completed", result.clone())
            .await
            .unwrap();
        assert!(
            matches!(admit_trial(&db, 1, &id, &fingerprint, "writing", json!({})).await.unwrap(), TrialAdmission::Existing { status, result: Some(saved) } if status == "completed" && saved == result)
        );
        assert!(
            admit_trial(&db, 1, &id, &"b".repeat(64), "writing", json!({}))
                .await
                .is_err()
        );
        assert!(
            finish_trial(&db, 1, &id, "completed", json!({"response":"overwritten"}))
                .await
                .is_err()
        );
        assert!(matches!(
            admit_trial(&db, 2, &id, &fingerprint, "writing", json!({}))
                .await
                .unwrap(),
            TrialAdmission::Start
        ));
        assert_eq!(
            trial_history(&db, 1, "writing").await.unwrap(),
            vec![result]
        );
        assert!(
            trial_history(&db, 2, "different_prompt")
                .await
                .unwrap()
                .is_empty()
        );
        let interrupted = uuid::Uuid::new_v4().to_string();
        admit_trial(&db, 1, &interrupted, &fingerprint, "writing", json!({}))
            .await
            .unwrap();
        record_request(&db, 1, &interrupted, json!({"messages":[]}), json!({"trial_id":interrupted,"status":"running","preview":{"request":"original request"}})).await.unwrap();
        recover_interrupted_trials(&db).await.unwrap();
        assert!(
            matches!(admit_trial(&db, 1, &interrupted, &fingerprint, "writing", json!({})).await.unwrap(),
            TrialAdmission::Existing { status, result: Some(result) } if status == "outcome_unknown" && result["preview"]["request"] == "original request")
        );
        assert!(
            record_request(&db, 1, &interrupted, json!({}), json!({}))
                .await
                .is_err()
        );
    }
}
