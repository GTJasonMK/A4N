//! Preserve every retired prompt configuration before activating region definitions.

use sea_orm::{ConnectionTrait, DbBackend, DbErr, Statement};
use sea_orm_migration::prelude::*;
use serde_json::Value;

const UP_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS prompt_configuration_archive (
    source_key TEXT PRIMARY KEY,
    record_json JSONB NOT NULL,
    archived_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
);
INSERT INTO prompt_configuration_archive (source_key, record_json)
SELECT key, to_jsonb(s) FROM system_settings s
WHERE left(key, 16) = 'prompt_override_'
   OR left(key, 16) = 'prompt_assembly_'
ON CONFLICT (source_key) DO NOTHING;
DO $$ BEGIN
    IF EXISTS (
        SELECT 1 FROM system_settings s
        WHERE (left(s.key, 16) = 'prompt_override_' OR left(s.key, 16) = 'prompt_assembly_')
          AND NOT EXISTS (SELECT 1 FROM prompt_configuration_archive a
                          WHERE a.source_key = s.key AND a.record_json = to_jsonb(s))
    ) THEN
        RAISE EXCEPTION 'Prompt archive verification failed; active configuration retained';
    END IF;
END $$;
DELETE FROM system_settings s USING prompt_configuration_archive a
WHERE a.source_key = s.key AND a.record_json = to_jsonb(s);
"#;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[sea_orm_migration::async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        if manager.get_database_backend() != DbBackend::Postgres {
            return Err(DbErr::Custom("提示词定义升级只支持 PostgreSQL".into()));
        }
        manager.get_connection().execute_unprepared(UP_SQL).await?;
        upgrade_persisted_requests(manager.get_connection()).await?;
        Ok(())
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        Err(DbErr::Custom(
            "提示词旧配置已归档；恢复须显式读取归档，不能覆盖当前调优成果".into(),
        ))
    }
}

async fn upgrade_persisted_requests(db: &impl ConnectionTrait) -> Result<(), DbErr> {
    let requests = db.query_all(Statement::from_string(DbBackend::Postgres,
        "SELECT id, arguments_json, arguments_sha256 FROM agent_execution WHERE execution_kind = 'model_call' AND jsonb_typeof(arguments_json->'context_manifest_json') = 'object' AND NOT (arguments_json ? 'context_input_index')".to_owned())).await?;
    for row in requests {
        let id: i64 = row.try_get("", "id")?;
        let mut value: Value = row.try_get("", "arguments_json")?;
        let previous: Option<String> = row.try_get("", "arguments_sha256")?;
        if previous.as_deref() != Some(canonical_digest(&value)?.as_str()) {
            return Err(DbErr::Custom(format!(
                "历史模型请求 {id} 的摘要不一致，未修改请求"
            )));
        }
        bind_legacy_input(&mut value)?;
        let digest = canonical_digest(&value)?;
        db.execute(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE agent_execution SET arguments_json = $2, arguments_sha256 = $3 WHERE id = $1",
            [id.into(), value.into(), digest.into()],
        ))
        .await?;
    }
    let messages = db
        .query_all(Statement::from_string(
            DbBackend::Postgres,
            "SELECT id, content FROM optimization_session_message WHERE role = 'system'".to_owned(),
        ))
        .await?;
    for row in messages {
        let id: i64 = row.try_get("", "id")?;
        let content: String = row.try_get("", "content")?;
        let Some(content) = upgrade_optimization_method(&content)? else {
            continue;
        };
        db.execute(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE optimization_session_message SET content = $2 WHERE id = $1",
            [id.into(), content.into()],
        ))
        .await?;
    }
    Ok(())
}

fn upgrade_optimization_method(content: &str) -> Result<Option<String>, DbErr> {
    if serde_json::from_str::<Value>(content)
        .ok()
        .is_some_and(|value| value.get("schema_version").is_some())
    {
        let definition: a4n_domain::prompt::PromptDefinition = serde_json::from_str(content)
            .map_err(|error| DbErr::Custom(format!("历史优化请求定义无效：{error}")))?;
        definition.validate().map_err(DbErr::Custom)?;
        return Ok(None);
    }
    let mut definition = a4n_domain::prompt::PromptDefinition::text(content.to_owned());
    definition
        .messages
        .push(a4n_domain::prompt::PromptMessageDefinition {
            id: "history".into(),
            role: None,
            source: a4n_domain::prompt::PromptMessageSource::History,
        });
    definition.validate().map_err(DbErr::Custom)?;
    serde_json::to_string(&definition)
        .map(Some)
        .map_err(|error| DbErr::Custom(error.to_string()))
}

fn canonical_digest(value: &Value) -> Result<String, DbErr> {
    serde_json_canonicalizer::to_string(value)
        .map(|text| a4n_domain::source_text_hash(&text))
        .map_err(|error| DbErr::Custom(error.to_string()))
}

fn bind_legacy_input(value: &mut Value) -> Result<(), DbErr> {
    let messages = value["messages"]
        .as_array()
        .ok_or_else(|| DbErr::Custom("历史模型请求缺少 messages".into()))?;
    let (index, message) = messages
        .iter()
        .enumerate()
        .find(|(_, message)| message["role"] != "system")
        .ok_or_else(|| DbErr::Custom("历史上下文请求缺少原始输入槽".into()))?;
    if message["role"] != "user"
        || !Value::is_null(&message["tool_calls"])
        || !Value::is_null(&message["tool_call_id"])
    {
        return Err(DbErr::Custom(
            "历史上下文输入槽指向工具回执或非用户消息，停止升级".into(),
        ));
    }
    value["context_input_index"] = serde_json::json!(index);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn optimization_upgrade_validates_declared_definitions_before_preserving_them() {
        let source = upgrade_optimization_method("原有方法").unwrap().unwrap();
        assert_eq!(upgrade_optimization_method(&source).unwrap(), None);
        let mut definition: Value = serde_json::from_str(&source).unwrap();
        definition["schema_version"] = json!(999);
        assert!(upgrade_optimization_method(&definition.to_string()).is_err());
        definition["schema_version"] = json!(1);
        definition["messages"][0]["role"] = json!("tool");
        assert!(upgrade_optimization_method(&definition.to_string()).is_err());
    }

    #[test]
    fn legacy_binding_keeps_tool_history_and_rejects_a_receipt_as_input() {
        let mut request = json!({"messages":[{"role":"system","content":"rules"},{"role":"user","content":"source"},{"role":"assistant","tool_calls":[{"id":"call-1"}]},{"role":"tool","tool_call_id":"call-1","content":"receipt"}]});
        let messages = request["messages"].clone();
        bind_legacy_input(&mut request).unwrap();
        assert_eq!(request["context_input_index"], 1);
        assert_eq!(request["messages"], messages);
        request["messages"][1] = json!({"role":"tool","tool_call_id":"call-1","content":"receipt"});
        assert!(bind_legacy_input(&mut request).is_err());
    }

    #[tokio::test]
    async fn persisted_request_upgrade_rehashes_the_actual_row_and_preserves_tool_receipts() {
        let db = crate::test_support::connect_unmigrated_test_database().await;
        db.execute_unprepared("CREATE TABLE agent_execution (id BIGINT PRIMARY KEY, execution_kind TEXT NOT NULL, arguments_json JSONB NOT NULL, arguments_sha256 TEXT);
            CREATE TABLE optimization_session_message (id BIGINT PRIMARY KEY, role TEXT NOT NULL, content TEXT NOT NULL);
            INSERT INTO optimization_session_message VALUES (1, 'system', '原有优化方法'), (2, 'user', '用户已有正文');").await.unwrap();
        let request = json!({"context_manifest_json":{}, "messages":[{"role":"system","content":"rules"},{"role":"user","content":"source"},{"role":"assistant","tool_calls":[{"id":"call-1"}]},{"role":"tool","tool_call_id":"call-1","content":"receipt"}]});
        db.execute(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO agent_execution VALUES (1, 'model_call', $1, $2)",
            [
                request.clone().into(),
                canonical_digest(&request).unwrap().into(),
            ],
        ))
        .await
        .unwrap();
        upgrade_persisted_requests(&db).await.unwrap();
        upgrade_persisted_requests(&db).await.unwrap();
        let row = db
            .query_one(Statement::from_string(
                DbBackend::Postgres,
                "SELECT arguments_json, arguments_sha256 FROM agent_execution WHERE id = 1",
            ))
            .await
            .unwrap()
            .unwrap();
        let upgraded: Value = row.try_get("", "arguments_json").unwrap();
        assert_eq!(upgraded["messages"], request["messages"]);
        assert_eq!(upgraded["context_input_index"], 1);
        assert_eq!(
            row.try_get::<String>("", "arguments_sha256").unwrap(),
            canonical_digest(&upgraded).unwrap()
        );
        let rows = db
            .query_all(Statement::from_string(
                DbBackend::Postgres,
                "SELECT id, content FROM optimization_session_message ORDER BY id",
            ))
            .await
            .unwrap();
        let definition: a4n_domain::prompt::PromptDefinition =
            serde_json::from_str(&rows[0].try_get::<String>("", "content").unwrap()).unwrap();
        assert_eq!(definition.regions[0].content, "原有优化方法");
        assert!(definition.messages.iter().any(|message| matches!(
            message.source,
            a4n_domain::prompt::PromptMessageSource::History
        )));
        assert_eq!(
            rows[1].try_get::<String>("", "content").unwrap(),
            "用户已有正文"
        );
        db.execute(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO agent_execution VALUES (2, 'model_call', $1, $2)",
            [request.clone().into(), "incorrect".into()],
        ))
        .await
        .unwrap();
        assert!(
            upgrade_persisted_requests(&db)
                .await
                .unwrap_err()
                .to_string()
                .contains("摘要不一致")
        );
        let unchanged = db
            .query_one(Statement::from_string(
                DbBackend::Postgres,
                "SELECT arguments_json FROM agent_execution WHERE id = 2",
            ))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            unchanged.try_get::<Value>("", "arguments_json").unwrap(),
            request
        );
    }

    #[tokio::test]
    async fn archives_all_scopes_verifies_restoration_and_rejects_a_changed_archive() {
        let db = crate::test_support::connect_unmigrated_test_database().await;
        db.execute_unprepared("CREATE TABLE system_settings (id BIGINT PRIMARY KEY, key TEXT UNIQUE NOT NULL, value JSONB NOT NULL, category TEXT NOT NULL, description TEXT, updated_at TIMESTAMP NOT NULL DEFAULT now());
            INSERT INTO system_settings(id,key,value,category) VALUES (1,'prompt_override_7_writing','\"旧项目模板\"','prompt_override'),(2,'prompt_assembly_global_call::writing','{\"blocks\":[]}','prompt_assembly'),(3,'prompt_assembly_project_7_call::writing','{\"blocks\":[1]}','prompt_assembly'),(4,'ui_theme','\"warm\"','ui');").await.unwrap();
        db.execute_unprepared(UP_SQL).await.unwrap();
        db.execute_unprepared(UP_SQL).await.unwrap();
        let archive = db.query_all(Statement::from_string(DbBackend::Postgres,"SELECT source_key, record_json FROM prompt_configuration_archive ORDER BY source_key".to_owned())).await.unwrap();
        assert_eq!(archive.len(), 3);
        let active = db
            .query_all(Statement::from_string(
                DbBackend::Postgres,
                "SELECT key FROM system_settings".to_owned(),
            ))
            .await
            .unwrap();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].try_get::<String>("", "key").unwrap(), "ui_theme");
        db.execute_unprepared("INSERT INTO system_settings SELECT (jsonb_populate_record(NULL::system_settings, record_json)).* FROM prompt_configuration_archive;").await.unwrap();
        let restored = db
            .query_all(Statement::from_string(
                DbBackend::Postgres,
                "SELECT key, value FROM system_settings WHERE key <> 'ui_theme'".to_owned(),
            ))
            .await
            .unwrap();
        assert_eq!(restored.len(), 3);
        db.execute_unprepared("UPDATE system_settings SET value = '\"changed\"' WHERE id=1")
            .await
            .unwrap();
        assert!(db.execute_unprepared(UP_SQL).await.is_err());
        let retained = db
            .query_all(Statement::from_string(
                DbBackend::Postgres,
                "SELECT id FROM system_settings".to_owned(),
            ))
            .await
            .unwrap();
        assert_eq!(retained.len(), 4);
    }
}
