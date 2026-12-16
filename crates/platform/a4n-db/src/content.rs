use a4n_domain::content::{ContentDocument, ContentDocumentRecord, ContentDocumentSummary};
use sea_orm::{ConnectionTrait, DbBackend, DbErr, QueryResult, Statement};
use serde_json::Value;

/// The project lock fences lifecycle changes; each document scope owns its revisions.
pub(crate) async fn save_call_document<C: ConnectionTrait>(
    db: &C,
    workflow_run_id: i64,
    call_key: &str,
    input_sha256: &str,
    input_fingerprint: &Value,
    document: &ContentDocument,
) -> Result<Option<i64>, DbErr> {
    ContentDocument::new(document.schema.clone(), document.data.clone()).map_err(DbErr::Custom)?;
    let source = db
        .query_one(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT project_id, chapter_id FROM workflow_run WHERE id = $1",
            [workflow_run_id.into()],
        ))
        .await?
        .ok_or_else(|| DbErr::Custom("创作内容的工作流不存在".into()))?;
    let Some(project_id) = source.try_get::<Option<i64>>("", "project_id")? else {
        return Ok(None);
    };
    lock_writable_project(db, project_id).await?;
    let chapter_id: Option<i64> = source.try_get("", "chapter_id")?;
    let scope_key = match chapter_id {
        Some(chapter_id) => format!("chapter:{chapter_id}:{call_key}"),
        None => format!("project:{call_key}"),
    };
    db.query_one(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
        [format!(
            "a4n:content:{project_id}:{}:{scope_key}",
            document.schema.producer
        )
        .into()],
    ))
    .await?;
    if let Some(existing) = db.query_one(Statement::from_sql_and_values(DbBackend::Postgres,
        "SELECT id, producer, schema_revision, data_json FROM content_document WHERE workflow_run_id = $1 AND call_key = $2 AND input_fingerprint_sha256 = $3",
        [workflow_run_id.into(), call_key.into(), input_sha256.into()])).await? {
        if existing.try_get::<String>("", "producer")? != document.schema.producer
            || existing.try_get::<String>("", "schema_revision")? != document.schema.revision
            || existing.try_get::<Value>("", "data_json")? != document.data {
            return Err(DbErr::Custom("同一模型调用已保存不同创作成果，拒绝覆盖".into()));
        }
        return existing.try_get("", "id").map(Some);
    }
    let definition = serde_json::to_value(&document.schema.definition)
        .map_err(|error| DbErr::Custom(error.to_string()))?;
    db.execute(Statement::from_sql_and_values(DbBackend::Postgres,
        "INSERT INTO content_schema_revision (producer, revision, definition_json) VALUES ($1, $2, $3) ON CONFLICT (producer, revision) DO NOTHING",
        [document.schema.producer.clone().into(), document.schema.revision.clone().into(), definition.clone().into()])).await?;
    let saved = db.query_one(Statement::from_sql_and_values(DbBackend::Postgres,
        "SELECT definition_json FROM content_schema_revision WHERE producer = $1 AND revision = $2",
        [document.schema.producer.clone().into(), document.schema.revision.clone().into()])).await?.ok_or_else(|| DbErr::Custom("创作内容 Schema 保存失败".into()))?;
    if saved.try_get::<Value>("", "definition_json")? != definition {
        return Err(DbErr::Custom("创作内容 Schema 版本冲突".into()));
    }
    let record = db.query_one(Statement::from_sql_and_values(DbBackend::Postgres,
        "INSERT INTO content_document (project_id, producer, scope_key, revision, schema_revision, data_json, workflow_run_id, call_key, chapter_id, input_fingerprint_sha256, source_refs_json)
         SELECT $1, $2, $3, COALESCE(MAX(revision), 0) + 1, $4, $5, $6, $7, $8, $9, $10
         FROM content_document WHERE project_id = $1 AND producer = $2 AND scope_key = $3 RETURNING id",
        [project_id.into(), document.schema.producer.clone().into(), scope_key.into(), document.schema.revision.clone().into(),
            document.data.clone().into(), workflow_run_id.into(), call_key.into(), chapter_id.into(), input_sha256.into(), input_fingerprint.clone().into()])).await?
        .ok_or_else(|| DbErr::Custom("创作内容保存失败".into()))?;
    record.try_get("", "id").map(Some)
}

pub async fn document_by_id(
    db: &impl ConnectionTrait,
    project_id: i64,
    document_id: i64,
) -> Result<Option<ContentDocumentRecord>, DbErr> {
    db.query_one(Statement::from_sql_and_values(DbBackend::Postgres,
        "SELECT d.*, s.definition_json FROM content_document d JOIN content_schema_revision s ON s.producer = d.producer AND s.revision = d.schema_revision
         WHERE d.project_id = $1 AND d.id = $2", [project_id.into(), document_id.into()])).await?
        .map(document_record).transpose()
}

pub async fn binding_document(
    db: &impl ConnectionTrait,
    project_id: i64,
    binding: &a4n_domain::content::ContentFieldBinding,
) -> Result<Option<ContentDocumentRecord>, DbErr> {
    if let Some(id) = binding.document_id {
        let record = document_by_id(db, project_id, id).await?;
        if record.as_ref().is_some_and(|record| {
            record.document.schema.producer != binding.producer
                || binding
                    .chapter_id
                    .is_some_and(|id| record.chapter_id != Some(id))
        }) {
            return Err(DbErr::Custom(
                "绑定成果的生成阶段或章节与资料来源不一致".into(),
            ));
        }
        return Ok(record);
    }
    db.query_one(Statement::from_sql_and_values(DbBackend::Postgres,
        "SELECT d.*, s.definition_json FROM content_document d JOIN content_schema_revision s ON s.producer = d.producer AND s.revision = d.schema_revision
         WHERE d.project_id = $1 AND d.producer = $2 AND d.retired_at IS NULL AND ($3::bigint IS NULL OR d.chapter_id = $3) ORDER BY d.id DESC LIMIT 1",
        [project_id.into(), binding.producer.clone().into(), binding.chapter_id.into()])).await?.map(document_record).transpose()
}

pub async fn list_documents(
    db: &impl ConnectionTrait,
    project_id: i64,
    producer: Option<&str>,
    chapter_id: Option<i64>,
    before_id: Option<i64>,
) -> Result<Vec<ContentDocumentSummary>, DbErr> {
    db.query_all(Statement::from_sql_and_values(DbBackend::Postgres,
        "SELECT id, project_id, producer, scope_key, revision, schema_revision, call_key, chapter_id, created_at, retired_at FROM content_document
         WHERE project_id = $1 AND ($2::text IS NULL OR producer = $2) AND ($3::bigint IS NULL OR chapter_id = $3)
           AND ($4::bigint IS NULL OR id < $4) ORDER BY id DESC LIMIT 25",
        [project_id.into(), producer.map(str::to_owned).into(), chapter_id.into(), before_id.into()])).await?
        .into_iter().map(|row| Ok(ContentDocumentSummary {
            id: row.try_get("", "id")?, project_id: row.try_get("", "project_id")?, producer: row.try_get("", "producer")?,
            scope_key: row.try_get("", "scope_key")?,
            revision: row.try_get("", "revision")?, schema_revision: row.try_get("", "schema_revision")?, call_key: row.try_get("", "call_key")?,
            chapter_id: row.try_get("", "chapter_id")?, created_at: row.try_get::<chrono::NaiveDateTime>("", "created_at")?.and_utc().to_rfc3339(),
            retired_at: row.try_get::<Option<chrono::NaiveDateTime>>("", "retired_at")?.map(|value| value.and_utc().to_rfc3339()),
        })).collect()
}

/// Editing and importing create immutable revisions; caller owns the transaction and permission check.
pub async fn save_document_revision(
    db: &impl ConnectionTrait,
    project_id: i64,
    document_id: Option<i64>,
    expected_revision: Option<i64>,
    document: &ContentDocument,
) -> Result<ContentDocumentRecord, DbErr> {
    ContentDocument::new(document.schema.clone(), document.data.clone()).map_err(DbErr::Custom)?;
    lock_writable_project(db, project_id).await?;
    let (scope, chapter_id, call_key) = if let Some(id) = document_id {
        let row = db.query_one(Statement::from_sql_and_values(DbBackend::Postgres,
            "SELECT producer, scope_key, call_key, chapter_id FROM content_document WHERE project_id = $1 AND id = $2",
            [project_id.into(), id.into()])).await?.ok_or_else(|| DbErr::Custom("创作内容不存在或不属于当前项目".into()))?;
        if row.try_get::<String>("", "producer")? != document.schema.producer {
            return Err(DbErr::Custom("编辑不能更改成果的生成阶段".into()));
        }
        (
            row.try_get::<String>("", "scope_key")?,
            row.try_get::<Option<i64>>("", "chapter_id")?,
            row.try_get::<String>("", "call_key")?,
        )
    } else {
        if expected_revision.is_some() {
            return Err(DbErr::Custom("导入新成果不能指定旧版本".into()));
        }
        let scope = format!("import:{}", uuid::Uuid::new_v4());
        (scope.clone(), None, scope)
    };
    db.query_one(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
        [format!(
            "a4n:content:{project_id}:{}:{scope}",
            document.schema.producer
        )
        .into()],
    ))
    .await?;
    let latest = db.query_one(Statement::from_sql_and_values(DbBackend::Postgres,
        "SELECT id, revision FROM content_document WHERE project_id = $1 AND producer = $2 AND scope_key = $3 ORDER BY revision DESC LIMIT 1",
        [project_id.into(), document.schema.producer.clone().into(), scope.clone().into()])).await?;
    if let Some(id) = document_id {
        let latest = latest
            .as_ref()
            .ok_or_else(|| DbErr::Custom("创作内容版本不存在".into()))?;
        if latest.try_get::<i64>("", "id")? != id
            || Some(latest.try_get::<i64>("", "revision")?) != expected_revision
        {
            return Err(DbErr::Custom(
                "创作成果已产生新版本，请读取最新版本后合并".into(),
            ));
        }
    }
    let revision = latest
        .as_ref()
        .map(|row| row.try_get::<i64>("", "revision"))
        .transpose()?
        .unwrap_or(0)
        + 1;
    let schema = serde_json::to_value(&document.schema.definition)
        .map_err(|error| DbErr::Custom(error.to_string()))?;
    db.execute(Statement::from_sql_and_values(DbBackend::Postgres,
        "INSERT INTO content_schema_revision (producer, revision, definition_json) VALUES ($1, $2, $3) ON CONFLICT (producer, revision) DO NOTHING",
        [document.schema.producer.clone().into(), document.schema.revision.clone().into(), schema.into()])).await?;
    let fingerprint = serde_json_canonicalizer::to_string(document)
        .map_err(|error| DbErr::Custom(error.to_string()))?;
    let row = db.query_one(Statement::from_sql_and_values(DbBackend::Postgres,
        "INSERT INTO content_document (project_id, producer, scope_key, revision, schema_revision, data_json, workflow_run_id, call_key, chapter_id, input_fingerprint_sha256, source_refs_json)
         VALUES ($1, $2, $3, $4, $5, $6, NULL, $7, $8, $9, $10) RETURNING id",
        [project_id.into(), document.schema.producer.clone().into(), scope.into(), revision.into(), document.schema.revision.clone().into(), document.data.clone().into(),
            call_key.into(), chapter_id.into(), a4n_domain::source_text_hash(&fingerprint).into(), serde_json::json!({"parent_document_id":document_id}).into()])).await?
        .ok_or_else(|| DbErr::Custom("创作成果保存失败".into()))?;
    document_by_id(db, project_id, row.try_get("", "id")?)
        .await?
        .ok_or_else(|| DbErr::Custom("创作成果保存后无法读取".into()))
}

fn document_record(row: QueryResult) -> Result<ContentDocumentRecord, DbErr> {
    let schema = a4n_domain::content::ContentSchemaRevision {
        producer: row.try_get("", "producer")?,
        revision: row.try_get("", "schema_revision")?,
        definition: serde_json::from_value(row.try_get("", "definition_json")?)
            .map_err(|error| DbErr::Custom(error.to_string()))?,
    };
    let document =
        ContentDocument::new(schema, row.try_get("", "data_json")?).map_err(DbErr::Custom)?;
    Ok(ContentDocumentRecord {
        id: row.try_get("", "id")?,
        project_id: row.try_get("", "project_id")?,
        scope_key: row.try_get("", "scope_key")?,
        revision: row.try_get("", "revision")?,
        workflow_run_id: row.try_get("", "workflow_run_id")?,
        call_key: row.try_get("", "call_key")?,
        chapter_id: row.try_get("", "chapter_id")?,
        document,
        created_at: row
            .try_get::<chrono::NaiveDateTime>("", "created_at")?
            .and_utc()
            .to_rfc3339(),
        retired_at: row
            .try_get::<Option<chrono::NaiveDateTime>>("", "retired_at")?
            .map(|value| value.and_utc().to_rfc3339()),
    })
}

async fn lock_writable_project(db: &impl ConnectionTrait, project_id: i64) -> Result<(), DbErr> {
    let project = crate::project::project_by_id_for_update(db, project_id)
        .await?
        .ok_or_else(|| DbErr::Custom("创作成果所属项目不存在".into()))?;
    if project.lifecycle_gate != crate::generation::PROJECT_GATE_ACTIVE {
        return Err(DbErr::Custom("项目正在重置或删除，不能写入创作成果".into()));
    }
    Ok(())
}

pub async fn retire_documents(
    db: &impl ConnectionTrait,
    project_id: i64,
    chapter_id: Option<i64>,
    preserve_workflow_run_id: Option<i64>,
) -> Result<(), DbErr> {
    db.execute(Statement::from_sql_and_values(DbBackend::Postgres,
        "UPDATE content_document SET retired_at = now() WHERE project_id = $1 AND retired_at IS NULL
         AND ($2::bigint IS NULL OR chapter_id = $2) AND ($3::bigint IS NULL OR workflow_run_id IS DISTINCT FROM $3)",
        [project_id.into(), chapter_id.into(), preserve_workflow_run_id.into()])).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use a4n_domain::content::{ContentSchemaDefinition, ContentSchemaRevision};
    use sea_orm::TransactionTrait;
    use serde_json::json;

    async fn latest_document(
        db: &impl ConnectionTrait,
        project_id: i64,
        producer: &str,
    ) -> Result<Option<ContentDocumentRecord>, DbErr> {
        binding_document(
            db,
            project_id,
            &a4n_domain::content::ContentFieldBinding {
                variable: "source".into(),
                producer: producer.into(),
                field_id: None,
                required: true,
                document_id: None,
                chapter_id: None,
            },
        )
        .await
    }

    #[tokio::test]
    async fn documents_keep_schema_history_rollback_atomically_and_never_cross_projects() {
        let db = a4n_migration::test_support::connect_test_database().await;
        a4n_test_support::database::ensure_test_user(&db, 1).await;
        let mut projects = Vec::new();
        for title in ["项目甲", "项目乙"] {
            projects.push(
                crate::project::create_project_record(
                    &db,
                    crate::project::CreateProjectRecordInput {
                        user_id: 1,
                        title: title.into(),
                        description: String::new(),
                        project_type: "novel_long".into(),
                    },
                )
                .await
                .unwrap()
                .id,
            );
        }
        let workflow = crate::workflow::upsert_workflow_run(
            &db,
            crate::workflow::UpsertWorkflowRunInput {
                business_key: "content-version-test".into(),
                workflow_kind: "content_version_test".into(),
                project_id: Some(projects[0]),
                root_project_id: None,
                source_snapshot_id: None,
                scope_table: Some("novel_project".into()),
                scope_id: Some(projects[0]),
                chapter_id: None,
                mode: None,
                input_fingerprint_json: Some(json!({})),
                status: "running".into(),
                current_step_key: None,
                active_task_id: None,
                can_resume: true,
                resume_block_reason: None,
                error_message: None,
            },
        )
        .await
        .unwrap()
        .id;
        let definition = ContentSchemaDefinition::new(json!({"type":"object","required":["mood"],"properties":{"mood":{"type":"string","x-a4n-field-id":"tone"}}})).unwrap();
        let original = ContentDocument::new(
            ContentSchemaRevision::new("writing".into(), definition.clone()).unwrap(),
            json!({"mood":"克制"}),
        )
        .unwrap();
        let tx = db.begin().await.unwrap();
        let first = save_call_document(
            &tx,
            workflow,
            "chapter:1",
            &"a".repeat(64),
            &json!({"input":"original"}),
            &original,
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            save_call_document(
                &tx,
                workflow,
                "chapter:1",
                &"a".repeat(64),
                &json!({"input":"original"}),
                &original
            )
            .await
            .unwrap(),
            Some(first)
        );
        tx.commit().await.unwrap();
        let mut renamed = definition.schema;
        let field = renamed["properties"]
            .as_object_mut()
            .unwrap()
            .remove("mood")
            .unwrap();
        renamed["properties"]["情绪"] = field;
        renamed["required"] = json!(["情绪"]);
        let changed = ContentDocument::new(
            ContentSchemaRevision::new(
                "writing".into(),
                ContentSchemaDefinition::new(renamed).unwrap(),
            )
            .unwrap(),
            json!({"情绪":"急切"}),
        )
        .unwrap();
        let tx = db.begin().await.unwrap();
        save_call_document(
            &tx,
            workflow,
            "chapter:1",
            &"b".repeat(64),
            &json!({"input":"changed"}),
            &changed,
        )
        .await
        .unwrap();
        tx.rollback().await.unwrap();
        assert_eq!(
            latest_document(&db, projects[0], "writing")
                .await
                .unwrap()
                .unwrap()
                .document,
            original
        );
        let tx = db.begin().await.unwrap();
        save_call_document(
            &tx,
            workflow,
            "chapter:1",
            &"b".repeat(64),
            &json!({"input":"changed"}),
            &changed,
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let latest = latest_document(&db, projects[0], "writing")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(latest.revision, 2);
        assert_eq!(latest.document.field("tone").unwrap(), json!("急切"));
        let old = db
            .query_one(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT data_json, schema_revision FROM content_document WHERE id = $1",
                [first.into()],
            ))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            old.try_get::<Value>("", "data_json").unwrap(),
            original.data
        );
        assert_eq!(
            old.try_get::<String>("", "schema_revision").unwrap(),
            original.schema.revision
        );
        assert!(
            latest_document(&db, projects[1], "writing")
                .await
                .unwrap()
                .is_none()
        );
        db.execute(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "DELETE FROM workflow_run WHERE id = $1",
            [workflow.into()],
        ))
        .await
        .unwrap();
        let retained = latest_document(&db, projects[0], "writing")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(retained.document, changed);
        assert_eq!(retained.workflow_run_id, None);
        let nested = a4n_domain::content::ContentDocumentDraft {
            producer: "writing".into(),
            schema: json!({"type":"object","required":["表达"],"properties":{"表达":{"type":"object","required":["语气"],"properties":{"语气":{"type":"string","x-a4n-field-id":"tone"}}}}}),
            data: json!({"表达":{"语气":"平静"}}),
        }.compile().unwrap();
        let tx = db.begin().await.unwrap();
        let edited = save_document_revision(
            &tx,
            projects[0],
            Some(retained.id),
            Some(retained.revision),
            &nested,
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(edited.revision, 3);
        assert_eq!(edited.document.field("tone").unwrap(), "平静");
        assert_eq!(
            document_by_id(&db, projects[0], first)
                .await
                .unwrap()
                .unwrap()
                .document,
            original
        );
        assert!(
            document_by_id(&db, projects[1], edited.id)
                .await
                .unwrap()
                .is_none()
        );
        let tx = db.begin().await.unwrap();
        assert!(
            save_document_revision(
                &tx,
                projects[0],
                Some(retained.id),
                Some(retained.revision),
                &nested
            )
            .await
            .is_err()
        );
        tx.rollback().await.unwrap();
        let binding = a4n_domain::content::ContentFieldBinding {
            variable: "tone".into(),
            producer: "writing".into(),
            field_id: Some("tone".into()),
            required: true,
            document_id: Some(first),
            chapter_id: None,
        };
        assert_eq!(
            binding_document(&db, projects[0], &binding)
                .await
                .unwrap()
                .unwrap()
                .document
                .field("tone")
                .unwrap(),
            "克制"
        );
        assert!(
            binding_document(&db, projects[1], &binding)
                .await
                .unwrap()
                .is_none()
        );
        let summaries = list_documents(&db, projects[0], Some("writing"), None, None)
            .await
            .unwrap();
        assert_eq!(summaries.len(), 3);
        assert_eq!(summaries[0].id, edited.id);
        let mut chapter_documents = Vec::new();
        for number in 1..=2 {
            use a4n_db_models::models::chapter::chapter;
            use sea_orm::{ActiveModelTrait, Set};
            let now = chrono::Utc::now().naive_utc();
            let chapter = chapter::ActiveModel {
                project_id: Set(projects[0]),
                chapter_number: Set(number),
                content: Set(String::new()),
                word_count: Set(0),
                status: Set("draft".into()),
                created_at: Set(now),
                updated_at: Set(now),
                ..Default::default()
            }
            .insert(&db)
            .await
            .unwrap();
            let run = crate::workflow::upsert_workflow_run(
                &db,
                crate::workflow::UpsertWorkflowRunInput {
                    business_key: format!("content-scope:{number}"),
                    workflow_kind: "content_version_test".into(),
                    project_id: Some(projects[0]),
                    root_project_id: None,
                    source_snapshot_id: None,
                    scope_table: Some("chapter".into()),
                    scope_id: Some(chapter.id),
                    chapter_id: Some(chapter.id),
                    mode: None,
                    input_fingerprint_json: Some(json!({})),
                    status: "running".into(),
                    current_step_key: None,
                    active_task_id: None,
                    can_resume: true,
                    resume_block_reason: None,
                    error_message: None,
                },
            )
            .await
            .unwrap();
            let tx = db.begin().await.unwrap();
            let id = save_call_document(
                &tx,
                run.id,
                "analysis",
                &"c".repeat(64),
                &json!({}),
                &original,
            )
            .await
            .unwrap()
            .unwrap();
            tx.commit().await.unwrap();
            let document = document_by_id(&db, projects[0], id).await.unwrap().unwrap();
            assert_eq!(
                document.revision, 1,
                "each chapter owns its revision sequence"
            );
            assert_eq!(document.chapter_id, Some(chapter.id));
            chapter_documents.push(document);
        }
        for record in &chapter_documents {
            let tx = db.begin().await.unwrap();
            let edited =
                save_document_revision(&tx, projects[0], Some(record.id), Some(1), &nested)
                    .await
                    .unwrap();
            tx.commit().await.unwrap();
            assert_eq!(edited.revision, 2);
            assert_eq!(edited.chapter_id, record.chapter_id);
        }
        let mut wrong_chapter = binding.clone();
        wrong_chapter.document_id = Some(chapter_documents[0].id);
        wrong_chapter.chapter_id = chapter_documents[1].chapter_id;
        assert!(
            binding_document(&db, projects[0], &wrong_chapter)
                .await
                .is_err()
        );
        let tx = db.begin().await.unwrap();
        retire_documents(&tx, projects[0], None, None)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert!(
            latest_document(&db, projects[0], "writing")
                .await
                .unwrap()
                .is_none()
        );
        let retired = document_by_id(&db, projects[0], edited.id)
            .await
            .unwrap()
            .unwrap();
        assert!(retired.retired_at.is_some());
        assert_eq!(retired.document, nested);
        assert_eq!(
            binding_document(&db, projects[0], &binding)
                .await
                .unwrap()
                .unwrap()
                .id,
            first
        );
    }
}
