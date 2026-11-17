use a4n_db::project::{
    CreateProjectRecordInput, ForeshadowingAnalysisDraft, ForeshadowingDbError,
    ForeshadowingFactUpdate, create_foreshadowing_record, create_project_record,
    delete_foreshadowing_record, sync_chapter_analysis_foreshadowing, update_foreshadowing_record,
};
use a4n_db_models::models::{chapter::chapter, character::foreshadowing_index};
use a4n_domain::character::{ForeshadowingRecordInput, ForeshadowingStatus};
use chrono::{Duration, Utc};
use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, Set, TransactionTrait};
use serde_json::json;

async fn setup_db() -> DatabaseConnection {
    a4n_migration::test_support::connect_test_database().await
}

fn resolved(id: i64) -> ForeshadowingFactUpdate {
    ForeshadowingFactUpdate {
        id,
        status: ForeshadowingStatus::Resolved,
        reason: "正文揭示真相".into(),
        evidence: vec!["章节正文".into()],
    }
}

async fn create_project(db: &DatabaseConnection) -> i64 {
    create_project_record(
        db,
        CreateProjectRecordInput {
            user_id: 1,
            title: "章节伏笔同步测试".to_string(),
            description: String::new(),
            project_type: "novel_long".to_string(),
        },
    )
    .await
    .expect("test project must be created")
    .id
}

async fn insert_chapter(
    db: &DatabaseConnection,
    project_id: i64,
    chapter_number: i32,
) -> chapter::Model {
    let now = Utc::now().naive_utc();
    chapter::ActiveModel {
        project_id: Set(project_id),
        outline_id: Set(None),
        chapter_number: Set(chapter_number),
        title: Set(Some(format!("第{chapter_number}章"))),
        content: Set("章节正文".to_string()),
        word_count: Set(4),
        status: Set(chapter::STATUS_DRAFT.to_string()),
        summary: Set(None),
        style_tags: Set(None),
        analysis_data: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await
    .expect("chapter must be inserted")
}

async fn insert_foreshadowing(
    db: &DatabaseConnection,
    project_id: i64,
    description: &str,
    setup_chapter: i32,
    payoff_chapter: Option<i32>,
    status: &str,
) -> foreshadowing_index::Model {
    let now = Utc::now().naive_utc();
    foreshadowing_index::ActiveModel {
        project_id: Set(project_id),
        description: Set(description.to_string()),
        setup_chapter: Set(setup_chapter),
        payoff_chapter: Set(payoff_chapter),
        status: Set(status.to_string()),
        related_characters: Set(None),
        importance: Set(3),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await
    .expect("foreshadowing must be inserted")
}

#[tokio::test]
async fn sync_resolves_idempotently_and_preserves_when_reanalysis_omits_it() {
    let db = setup_db().await;
    let project_id = create_project(&db).await;
    let chapter = insert_chapter(&db, project_id, 8).await;
    let source = a4n_db::project::chapter_source_snapshot_from_model(&chapter);
    let planted = insert_foreshadowing(&db, project_id, "门后的脚步声", 2, None, "pending").await;

    let first = sync_chapter_analysis_foreshadowing(
        &db,
        source.clone(),
        Vec::new(),
        vec![resolved(planted.id)],
    )
    .await
    .expect("first resolution must succeed");
    let repeated = sync_chapter_analysis_foreshadowing(
        &db,
        source.clone(),
        Vec::new(),
        vec![resolved(planted.id)],
    )
    .await
    .expect("same resolution must be idempotent");
    assert_eq!(
        first
            .resolved
            .iter()
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        [planted.id]
    );
    assert_eq!(
        repeated
            .existing
            .iter()
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        [planted.id]
    );
    let resolved = foreshadowing_index::Entity::find_by_id(planted.id)
        .one(&db)
        .await
        .expect("lookup")
        .expect("foreshadowing");
    assert_eq!(resolved.status, "resolved");
    assert_eq!(resolved.payoff_chapter, Some(8));

    sync_chapter_analysis_foreshadowing(&db, source, Vec::new(), Vec::new())
        .await
        .expect("omitted resolution must remain unchanged");
    let preserved = foreshadowing_index::Entity::find_by_id(planted.id)
        .one(&db)
        .await
        .expect("lookup")
        .expect("foreshadowing");
    assert_eq!(preserved.status, "resolved");
    assert_eq!(preserved.payoff_chapter, Some(8));
}

#[tokio::test]
async fn sync_reports_created_updated_and_existing_setups() {
    let db = setup_db().await;
    let project_id = create_project(&db).await;
    let chapter = insert_chapter(&db, project_id, 8).await;
    insert_foreshadowing(&db, project_id, "保持不变", 8, None, "pending").await;
    insert_foreshadowing(&db, project_id, "需要更新", 8, None, "pending").await;

    let result = sync_chapter_analysis_foreshadowing(
        &db,
        a4n_db::project::chapter_source_snapshot_from_model(&chapter),
        vec![
            ForeshadowingAnalysisDraft {
                description: "保持不变".to_string(),
                existing_id: None,
                evidence: "章节正文".into(),
                related_characters: None,
                importance: 3,
            },
            ForeshadowingAnalysisDraft {
                description: "需要更新".to_string(),
                existing_id: None,
                evidence: "章节正文".into(),
                related_characters: Some(json!(["主角"])),
                importance: 5,
            },
            ForeshadowingAnalysisDraft {
                description: "本章新增".to_string(),
                existing_id: None,
                evidence: "章节正文".into(),
                related_characters: None,
                importance: 4,
            },
        ],
        Vec::new(),
    )
    .await
    .expect("setup sync must report its actions");

    assert_eq!(result.existing[0].description, "保持不变");
    assert_eq!(result.updated[0].description, "需要更新");
    assert_eq!(result.updated[0].importance, 5);
    assert_eq!(result.updated[0].related_characters, Some(json!(["主角"])));
    assert_eq!(result.created[0].description, "本章新增");
}

#[tokio::test]
async fn repeated_setups_sharing_evidence_keep_their_distinct_identities() {
    let db = setup_db().await;
    let project_id = create_project(&db).await;
    let chapter = insert_chapter(&db, project_id, 8).await;
    let source = a4n_db::project::chapter_source_snapshot_from_model(&chapter);
    let drafts =
        ["门后的人是谁", "门后的脚步何时停止"].map(|description| ForeshadowingAnalysisDraft {
            existing_id: None,
            description: description.into(),
            evidence: "章节正文".into(),
            related_characters: None,
            importance: 3,
        });
    let first = sync_chapter_analysis_foreshadowing(&db, source.clone(), drafts.to_vec(), vec![])
        .await
        .unwrap();
    let again = sync_chapter_analysis_foreshadowing(&db, source.clone(), drafts.to_vec(), vec![])
        .await
        .expect("unchanged descriptions must disambiguate shared evidence");
    assert_eq!(
        again.current.iter().map(|item| item.id).collect::<Vec<_>>(),
        first.current.iter().map(|item| item.id).collect::<Vec<_>>()
    );
    assert!(again.created.is_empty());
    let tx = db.begin().await.unwrap();
    a4n_db::fact_feedback::invalidate_feedback_sources(&tx, project_id, 8)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(
        foreshadowing_index::Entity::find()
            .all(&db)
            .await
            .unwrap()
            .is_empty()
    );
    let restored =
        sync_chapter_analysis_foreshadowing(&db, source.clone(), drafts.to_vec(), vec![])
            .await
            .expect("retracted identities must also survive reanalysis");
    assert_eq!(
        restored
            .current
            .iter()
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        first.current.iter().map(|item| item.id).collect::<Vec<_>>()
    );
    let mut ambiguous = drafts[0].clone();
    ambiguous.description = "改写后无法确定是哪一条".into();
    assert!(
        sync_chapter_analysis_foreshadowing(&db, source.clone(), vec![ambiguous.clone()], vec![])
            .await
            .unwrap_err()
            .to_string()
            .contains("多个伏笔")
    );
    ambiguous.existing_id = Some(first.current[0].id);
    sync_chapter_analysis_foreshadowing(&db, source, vec![ambiguous], vec![])
        .await
        .unwrap();
    let rows = foreshadowing_index::Entity::find().all(&db).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows.iter()
            .find(|row| row.id == first.current[1].id)
            .unwrap()
            .description,
        drafts[1].description
    );
}

#[tokio::test]
async fn sync_preserves_setup_that_a_repeat_analysis_does_not_return() {
    let db = setup_db().await;
    let project_id = create_project(&db).await;
    let chapter = insert_chapter(&db, project_id, 8).await;
    let planted = insert_foreshadowing(&db, project_id, "门后的脚步声", 8, None, "pending").await;

    sync_chapter_analysis_foreshadowing(
        &db,
        a4n_db::project::chapter_source_snapshot_from_model(&chapter),
        Vec::new(),
        Vec::new(),
    )
    .await
    .expect("repeat analysis omission must be non-destructive");

    assert!(
        foreshadowing_index::Entity::find_by_id(planted.id)
            .one(&db)
            .await
            .expect("lookup")
            .is_some()
    );
}

#[tokio::test]
async fn invalid_resolution_rolls_back_current_chapter_reopen() {
    let db = setup_db().await;
    let project_id = create_project(&db).await;
    let chapter = insert_chapter(&db, project_id, 8).await;
    let existing = insert_foreshadowing(&db, project_id, "旧友身份", 2, Some(8), "resolved").await;

    let error = sync_chapter_analysis_foreshadowing(
        &db,
        a4n_db::project::chapter_source_snapshot_from_model(&chapter),
        Vec::new(),
        vec![resolved(i64::MAX)],
    )
    .await
    .expect_err("unknown id must fail");
    assert!(matches!(
        error,
        ForeshadowingDbError::InvalidResolutionTarget { .. }
    ));

    let unchanged = foreshadowing_index::Entity::find_by_id(existing.id)
        .one(&db)
        .await
        .expect("lookup")
        .expect("foreshadowing");
    assert_eq!(unchanged.status, "resolved");
    assert_eq!(unchanged.payoff_chapter, Some(8));
}

#[tokio::test]
async fn stale_chapter_source_rejects_all_foreshadowing_writes() {
    let db = setup_db().await;
    let project_id = create_project(&db).await;
    let chapter = insert_chapter(&db, project_id, 8).await;
    let source = a4n_db::project::chapter_source_snapshot_from_model(&chapter);
    let pending = insert_foreshadowing(&db, project_id, "门后的脚步声", 2, None, "pending").await;
    let mut changed: chapter::ActiveModel = chapter.into();
    changed.content = Set("用户重写后的正文".to_string());
    changed.updated_at = Set(source.updated_at + Duration::seconds(1));
    changed
        .update(&db)
        .await
        .expect("chapter rewrite must succeed");

    let error = sync_chapter_analysis_foreshadowing(
        &db,
        source,
        vec![ForeshadowingAnalysisDraft {
            description: "旧模型识别的新伏笔".to_string(),
            existing_id: None,
            evidence: "章节正文".into(),
            related_characters: None,
            importance: 3,
        }],
        vec![resolved(pending.id)],
    )
    .await
    .expect_err("stale chapter analysis must not write foreshadowing");
    assert!(matches!(
        error,
        ForeshadowingDbError::InvalidState { current, .. }
            if current == "chapter_source_changed"
    ));

    let unchanged = foreshadowing_index::Entity::find_by_id(pending.id)
        .one(&db)
        .await
        .expect("lookup")
        .expect("pending foreshadowing must remain");
    assert_eq!(unchanged.status, "pending");
    assert_eq!(unchanged.payoff_chapter, None);
    assert_eq!(
        foreshadowing_index::Entity::find()
            .all(&db)
            .await
            .expect("foreshadowing rows must load")
            .len(),
        1
    );
}

#[tokio::test]
async fn fact_updates_reject_foreign_future_and_unquoted_evidence() {
    let db = setup_db().await;
    let project_id = create_project(&db).await;
    let other = create_project(&db).await;
    let chapter = insert_chapter(&db, project_id, 8).await;
    let foreign = insert_foreshadowing(&db, other, "另一项目", 2, None, "pending").await;
    let future = insert_foreshadowing(&db, project_id, "未来伏笔", 9, None, "pending").await;
    let future_payoff =
        insert_foreshadowing(&db, project_id, "未来回收", 2, Some(9), "resolved").await;
    for id in [foreign.id, future.id, future_payoff.id] {
        let error = sync_chapter_analysis_foreshadowing(
            &db,
            a4n_db::project::chapter_source_snapshot_from_model(&chapter),
            vec![],
            vec![resolved(id)],
        )
        .await
        .unwrap_err();
        assert!(matches!(
            error,
            ForeshadowingDbError::InvalidResolutionTarget { .. }
        ));
    }
    let pending = insert_foreshadowing(&db, project_id, "待回收", 2, None, "pending").await;
    let mut unquoted = resolved(pending.id);
    unquoted.evidence = vec!["正文中不存在的句子".into()];
    let error = sync_chapter_analysis_foreshadowing(
        &db,
        a4n_db::project::chapter_source_snapshot_from_model(&chapter),
        vec![],
        vec![unquoted],
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("原文证据"));
    assert_eq!(
        foreshadowing_index::Entity::find_by_id(pending.id)
            .one(&db)
            .await
            .unwrap()
            .unwrap()
            .status,
        "pending"
    );
}

#[tokio::test]
async fn cleanup_retracts_recorded_payoffs_and_preserves_manual_records() {
    let db = setup_db().await;
    let project_id = create_project(&db).await;
    let chapter = insert_chapter(&db, project_id, 8).await;
    let current_setup =
        insert_foreshadowing(&db, project_id, "本章新伏笔", 8, None, "pending").await;
    let manual_payoff =
        insert_foreshadowing(&db, project_id, "作者回收旧伏笔", 2, Some(8), "resolved").await;
    let automatic_payoff =
        insert_foreshadowing(&db, project_id, "正文回收旧伏笔", 4, None, "pending").await;
    sync_chapter_analysis_foreshadowing(
        &db,
        a4n_db::project::chapter_source_snapshot_from_model(&chapter),
        vec![],
        vec![resolved(automatic_payoff.id)],
    )
    .await
    .unwrap();
    let unrelated = insert_foreshadowing(&db, project_id, "其他章节伏笔", 3, None, "pending").await;

    let tx = db.begin().await.expect("transaction");
    let result = a4n_db::fact_feedback::invalidate_feedback_sources(&tx, project_id, 8)
        .await
        .expect("cleanup");
    tx.commit().await.expect("commit");
    assert_eq!(result.foreshadowing_ids, [automatic_payoff.id]);
    assert!(
        foreshadowing_index::Entity::find_by_id(current_setup.id)
            .one(&db)
            .await
            .expect("lookup")
            .is_some()
    );
    let reopened = foreshadowing_index::Entity::find_by_id(automatic_payoff.id)
        .one(&db)
        .await
        .expect("lookup")
        .expect("payoff");
    assert_eq!(reopened.status, "pending");
    assert_eq!(reopened.payoff_chapter, None);
    let preserved = foreshadowing_index::Entity::find_by_id(manual_payoff.id)
        .one(&db)
        .await
        .expect("lookup")
        .expect("second payoff");
    assert_eq!(preserved.status, "resolved");
    assert_eq!(preserved.payoff_chapter, Some(8));
    assert!(
        foreshadowing_index::Entity::find_by_id(unrelated.id)
            .one(&db)
            .await
            .expect("lookup")
            .is_some()
    );
}

#[tokio::test]
async fn ambiguous_evidence_requires_an_explicit_identity() {
    let db = setup_db().await;
    let project_id = create_project(&db).await;
    let chapter = insert_chapter(&db, project_id, 1).await;
    let draft = |description: &str| ForeshadowingAnalysisDraft {
        existing_id: None,
        description: description.into(),
        evidence: "章节正文".into(),
        related_characters: None,
        importance: 3,
    };
    let result = sync_chapter_analysis_foreshadowing(
        &db,
        a4n_db::project::chapter_source_snapshot_from_model(&chapter),
        vec![draft("门后的脚步声"), draft("窗外的影子")],
        vec![],
    )
    .await
    .unwrap();
    let error = sync_chapter_analysis_foreshadowing(
        &db,
        a4n_db::project::chapter_source_snapshot_from_model(&chapter),
        vec![draft("重述线索")],
        vec![],
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("对应多个伏笔"));
    let mut identified = draft("门后的脚步声");
    identified.existing_id = Some(result.created[0].id);
    let repeated = sync_chapter_analysis_foreshadowing(
        &db,
        a4n_db::project::chapter_source_snapshot_from_model(&chapter),
        vec![identified],
        vec![],
    )
    .await
    .unwrap();
    assert_eq!(repeated.existing, [result.created[0].clone()]);
}

#[tokio::test]
async fn manual_foreshadowing_crud_rejects_stale_forms() {
    let db = setup_db().await;
    let project_id = create_project(&db).await;
    let created = create_foreshadowing_record(
        &db,
        project_id,
        ForeshadowingRecordInput {
            description: "  门后的脚步声  ".to_string(),
            setup_chapter: 2,
            payoff_chapter: None,
            status: ForeshadowingStatus::Pending,
            related_characters: vec![" 主角 ".to_string(), "主角".to_string()],
            importance: 4,
        },
    )
    .await
    .expect("manual record must be created");
    assert_eq!(created.description, "门后的脚步声");
    assert_eq!(created.related_characters, Some(json!(["主角"])));

    let stale_version = created.updated_at.to_string();
    let updated = update_foreshadowing_record(
        &db,
        project_id,
        created.id,
        &stale_version,
        ForeshadowingRecordInput {
            description: created.description.clone(),
            setup_chapter: 2,
            payoff_chapter: Some(8),
            status: ForeshadowingStatus::Resolved,
            related_characters: vec!["主角".to_string(), "旧友".to_string()],
            importance: 5,
        },
    )
    .await
    .expect("current form must update");

    let error = delete_foreshadowing_record(&db, project_id, created.id, &stale_version)
        .await
        .expect_err("stale form must not delete newer data");
    assert!(matches!(
        error,
        ForeshadowingDbError::InvalidState { current, .. }
            if current == "foreshadowing_source_changed"
    ));
    delete_foreshadowing_record(&db, project_id, updated.id, &updated.updated_at.to_string())
        .await
        .expect("current form must delete");
    assert!(
        foreshadowing_index::Entity::find_by_id(created.id)
            .one(&db)
            .await
            .expect("lookup")
            .is_none()
    );
}
