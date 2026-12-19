use a4n_db::cleanup_outbox::{
    GenerationArtifactUnbindPayload, GenerationCleanupScope,
    insert_generation_artifact_unbind_intent,
};
use a4n_db::generation::{
    GenerationTaskPersistenceError, PersistGenerationCheckpointInput, ReserveGenerationTaskInput,
    begin_project_lifecycle_gate, bind_generation_task_to_workflow, canonical_json_sha256,
    expire_generation_snapshot_bodies, extend_generation_sequence_lease,
    list_active_generation_task_checkpoints, list_generation_task_history_checkpoints,
    load_generation_task, persist_generation_cancel_requested_batch, persist_generation_checkpoint,
    persist_generation_status_changed, persist_generation_terminal,
    purge_expired_generation_task_trees, reserve_generation_task, restore_project_lifecycle_gate,
};
use a4n_db::workflow::{
    ClaimExclusiveWorkflowRunInput, UpsertWorkflowRunInput, claim_exclusive_workflow_run,
    mark_workflow_status,
};
use a4n_db_models::models::{
    asset::object_profile,
    chapter::chapter,
    generation::generation_start_request,
    project::{novel_project, project_member},
    scene::scene_profile,
    task::{task_dependency, task_queue},
};
use a4n_domain::generation::{
    GenerationTaskListCursor, LifecycleGateClaimState, ProjectLifecycleOperation,
};
use a4n_domain::workflow::{WORKFLOW_STATUS_COMPLETED, WORKFLOW_STATUS_FAILED};
use a4n_domain::{
    object_profile::ObjectProfileRecordInput, scene_profile::SceneProfileRecordInput,
};
use a4n_migration::test_support::connect_test_database;
use a4n_queue::priority::{TaskKind, TaskPriority};
use a4n_service_protocol::{
    DraftDisposition, GENERATION_EVENT_SCHEMA_VERSION, GenerationDeliveryMode, GenerationEvent,
    GenerationTaskEvent, GenerationTaskStatus, InterruptedEvent, InterruptionReason,
};
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait,
    QueryFilter, Set, Statement, TransactionTrait,
};
use serde_json::json;
use uuid::Uuid;

async fn connect_generation_test_database() -> DatabaseConnection {
    let db = connect_test_database().await;
    a4n_db::package::ensure_host_package_states(&db, &["ai-workflow".to_string()])
        .await
        .unwrap();
    db
}

fn scene_profile_input(name: &str) -> SceneProfileRecordInput {
    SceneProfileRecordInput {
        name: name.to_string(),
        normalized_name: name.to_string(),
        aliases_json: json!([]),
        scene_type: "location".to_string(),
        importance: "major".to_string(),
        parent_scene_id: None,
        base_description: "场景描述".to_string(),
        visual_description: "场景外观".to_string(),
        spatial_layout: "空间布局".to_string(),
        atmosphere: "气氛".to_string(),
        entry_points_json: json!([]),
        rules_json: json!([]),
        first_seen_chapter: 1,
        last_seen_chapter: 1,
        evidence_json: json!([]),
        image_prompt_seed: String::new(),
    }
}

fn object_profile_input(name: &str) -> ObjectProfileRecordInput {
    ObjectProfileRecordInput {
        name: name.to_string(),
        normalized_name: name.to_string(),
        aliases_json: json!([]),
        object_type: "prop".to_string(),
        importance: "primary".to_string(),
        visual_description: "物体外观".to_string(),
        material_and_state: "材质与状态".to_string(),
        story_usage: "剧情用途".to_string(),
        visual_usage: "画面用途".to_string(),
        generation_usage: "生成用途".to_string(),
        location_context: None,
        first_seen_chapter: 1,
        last_seen_chapter: 1,
        evidence_json: json!([]),
        image_prompt_seed: String::new(),
    }
}

#[tokio::test]
async fn project_mutations_reject_a_project_after_its_reset_gate_starts() {
    let db = connect_generation_test_database().await;
    let suffix = Uuid::new_v4().simple().to_string();
    let user = a4n_db::auth::create_user_summary(
        &db,
        &format!("generation_reset_write_{suffix}"),
        &format!("generation_reset_write_{suffix}@example.invalid"),
        "generation-test-password",
        "user",
    )
    .await
    .unwrap();
    let project = a4n_db::project::create_project_record(
        &db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: user.id,
            title: format!("generation reset write {suffix}"),
            description: String::new(),
            project_type: "novel_long".to_string(),
        },
    )
    .await
    .unwrap();
    let collaborator = a4n_db::auth::create_user_summary(
        &db,
        &format!("generation_reset_collaborator_{suffix}"),
        &format!("generation_reset_collaborator_{suffix}@example.invalid"),
        "generation-test-password",
        "user",
    )
    .await
    .unwrap();
    let now = Utc::now().naive_utc();
    project_member::ActiveModel {
        project_id: Set(project.id),
        user_id: Set(collaborator.id),
        role: Set("editor".to_string()),
        invited_by_user_id: Set(user.id),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&db)
    .await
    .unwrap();

    a4n_db::generation::require_project_lifecycle_active(&db, collaborator.id, project.id)
        .await
        .unwrap();
    a4n_db::generation::require_project_owner_lifecycle_active(&db, project.id)
        .await
        .unwrap();
    let claim =
        begin_project_lifecycle_gate(&db, project.id, user.id, ProjectLifecycleOperation::Reset)
            .await
            .unwrap();
    assert_eq!(claim.state, LifecycleGateClaimState::Started);

    assert!(matches!(
        a4n_db::generation::require_project_lifecycle_active(&db, collaborator.id, project.id)
            .await,
        Err(a4n_db::generation::GenerationLifecycleGateError::Blocked(_))
    ));
    assert!(matches!(
        a4n_db::generation::require_project_owner_lifecycle_active(&db, project.id).await,
        Err(a4n_db::generation::GenerationLifecycleGateError::Blocked(_))
    ));
    restore_project_lifecycle_gate(&db, project.id, ProjectLifecycleOperation::Reset)
        .await
        .unwrap();
}

#[tokio::test]
async fn reset_gate_rejects_user_scene_and_object_profile_mutations() {
    let db = connect_generation_test_database().await;
    let suffix = Uuid::new_v4().simple().to_string();
    let user = a4n_db::auth::create_user_summary(
        &db,
        &format!("generation_profile_reset_{suffix}"),
        &format!("generation_profile_reset_{suffix}@example.invalid"),
        "generation-test-password",
        "user",
    )
    .await
    .unwrap();
    let project = a4n_db::project::create_project_record(
        &db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: user.id,
            title: format!("generation profile reset {suffix}"),
            description: String::new(),
            project_type: "novel_long".to_string(),
        },
    )
    .await
    .unwrap();
    let scene = a4n_db::scene_profile::create_scene_profile_record_checked(
        &db,
        project.id,
        scene_profile_input("原场景"),
    )
    .await
    .unwrap();
    let object = a4n_db::asset::create_object_profile_read_record(
        &db,
        project.id,
        object_profile_input("原物体"),
    )
    .await
    .unwrap();
    let mut active: novel_project::ActiveModel = novel_project::Entity::find_by_id(project.id)
        .one(&db)
        .await
        .unwrap()
        .unwrap()
        .into();
    active.lifecycle_gate = Set("resetting".to_string());
    active.update(&db).await.unwrap();

    assert!(matches!(
        a4n_db::fact_feedback::apply_consolidation(
            &db,
            a4n_db::fact_feedback::ConsolidationApplyInput {
                project_id: project.id,
                workflow_run_id: 1,
                expected_blueprint_version: None,
                sources: Vec::new(),
                changes: Vec::new(),
            },
        )
        .await,
        Err(a4n_db::fact_feedback::FactFeedbackDbError::InvalidState { .. })
    ));

    for result in [
        a4n_db::scene_profile::create_scene_profile_record_checked(
            &db,
            project.id,
            scene_profile_input("新场景"),
        )
        .await
        .map(|_| ()),
        a4n_db::scene_profile::update_scene_profile_record_checked(
            &db,
            scene.id,
            &scene.updated_at.to_string(),
            scene_profile_input("更新场景"),
        )
        .await
        .map(|_| ()),
        a4n_db::scene_profile::delete_scene_profile_records(&db, scene.id).await,
    ] {
        assert!(matches!(
            result,
            Err(a4n_db::scene_profile::SceneProfileDbError::InvalidState { .. })
        ));
    }
    for result in [
        a4n_db::asset::create_object_profile_read_record(
            &db,
            project.id,
            object_profile_input("新物体"),
        )
        .await
        .map(|_| ()),
        a4n_db::asset::update_object_profile_read_record(
            &db,
            object.id,
            &object.updated_at.to_string(),
            object_profile_input("更新物体"),
        )
        .await
        .map(|_| ()),
        a4n_db::asset::delete_object_profile_record(&db, object.id).await,
    ] {
        assert!(matches!(
            result,
            Err(a4n_db::asset::AssetDbError::InvalidState { .. })
        ));
    }

    assert!(
        scene_profile::Entity::find_by_id(scene.id)
            .one(&db)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        object_profile::Entity::find_by_id(object.id)
            .one(&db)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn profile_updates_reject_stale_edit_versions() {
    let db = connect_generation_test_database().await;
    let suffix = Uuid::new_v4().simple().to_string();
    let user = a4n_db::auth::create_user_summary(
        &db,
        &format!("generation_profile_version_{suffix}"),
        &format!("generation_profile_version_{suffix}@example.invalid"),
        "generation-test-password",
        "user",
    )
    .await
    .unwrap();
    let project = a4n_db::project::create_project_record(
        &db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: user.id,
            title: format!("profile version {suffix}"),
            description: String::new(),
            project_type: "novel_long".to_string(),
        },
    )
    .await
    .unwrap();
    let scene = a4n_db::scene_profile::create_scene_profile_record_checked(
        &db,
        project.id,
        scene_profile_input("旧场景"),
    )
    .await
    .unwrap();
    let object = a4n_db::asset::create_object_profile_read_record(
        &db,
        project.id,
        object_profile_input("旧物体"),
    )
    .await
    .unwrap();
    let stale_scene_version = scene.updated_at.to_string();
    let stale_object_version = object.updated_at.to_string();

    a4n_db::scene_profile::update_scene_profile_record_checked(
        &db,
        scene.id,
        &stale_scene_version,
        scene_profile_input("新场景"),
    )
    .await
    .unwrap();
    a4n_db::asset::update_object_profile_read_record(
        &db,
        object.id,
        &stale_object_version,
        object_profile_input("新物体"),
    )
    .await
    .unwrap();

    let stale_scene = a4n_db::scene_profile::update_scene_profile_record_checked(
        &db,
        scene.id,
        &stale_scene_version,
        scene_profile_input("旧窗口覆盖"),
    )
    .await
    .unwrap_err();
    assert!(stale_scene.to_string().contains("场景档案已被其他操作修改"));
    let stale_object = a4n_db::asset::update_object_profile_read_record(
        &db,
        object.id,
        &stale_object_version,
        object_profile_input("旧窗口覆盖"),
    )
    .await
    .unwrap_err();
    assert!(
        stale_object
            .to_string()
            .contains("物体档案已被其他操作修改")
    );

    assert_eq!(
        a4n_db::scene_profile::scene_profile_by_id(&db, scene.id)
            .await
            .unwrap()
            .name,
        "新场景"
    );
    assert_eq!(
        a4n_db::asset::object_profile_by_id(&db, object.id)
            .await
            .unwrap()
            .name,
        "新物体"
    );
}

#[tokio::test]
async fn reset_gate_rejects_character_profile_and_timeline_mutations() {
    let db = connect_generation_test_database().await;
    let suffix = Uuid::new_v4().simple().to_string();
    let user = a4n_db::auth::create_user_summary(
        &db,
        &format!("generation_character_reset_{suffix}"),
        &format!("generation_character_reset_{suffix}@example.invalid"),
        "generation-test-password",
        "user",
    )
    .await
    .unwrap();
    let project = a4n_db::project::create_project_record(
        &db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: user.id,
            title: format!("generation character reset {suffix}"),
            description: String::new(),
            project_type: "novel_long".to_string(),
        },
    )
    .await
    .unwrap();
    let base_attributes = json!({
        "explicit_attributes": {},
        "implicit_attributes": {},
        "social_attributes": {},
    });
    let profile = a4n_db::character::create_profile_domain_record(
        &db,
        project.id,
        "原角色",
        base_attributes.clone(),
    )
    .await
    .unwrap();
    let mut active: novel_project::ActiveModel = novel_project::Entity::find_by_id(project.id)
        .one(&db)
        .await
        .unwrap()
        .unwrap()
        .into();
    active.lifecycle_gate = Set("resetting".to_string());
    active.update(&db).await.unwrap();

    assert!(matches!(
        a4n_db::character::create_profile_domain_record(
            &db,
            project.id,
            "新角色",
            base_attributes,
        )
        .await,
        Err(a4n_db::character::CharacterProfileCreateError::InvalidState { .. })
    ));
    assert!(matches!(
        a4n_db::character::delete_profile_cascade_transaction(&db, profile.id).await,
        Err(a4n_db::character::CharacterProfileDeleteError::InvalidState { .. })
    ));
    assert!(matches!(
        a4n_db::character::add_profile_attribute(
            &db,
            a4n_domain::character::CharacterAttributeValueChangeInput {
                profile_id: profile.id,
                chapter_number: 1,
                category: "explicit".to_string(),
                key: "勇气".to_string(),
                value: json!("坚定"),
                change_description: None,
                cause: "作者手工修改".to_string(),
                evidence: "复现输入".to_string(),
            },
        )
        .await,
        Err(a4n_db::character::CharacterDbError::InvalidState { .. })
    ));
    assert!(matches!(
        a4n_db::character::request_attribute_deletion_record(
            &db,
            a4n_domain::character::CharacterAttributeDeletionRequestInput {
                profile_id: profile.id,
                category: "explicit".to_string(),
                key: "勇气".to_string(),
                chapter_number: 1,
                reason: "作者请求删除".to_string(),
                evidence: "复现输入".to_string(),
            },
        )
        .await,
        Err(a4n_db::character::CharacterDbError::InvalidState { .. })
    ));
    assert!(matches!(
        a4n_db::character::reset_deletion_marks_in(
            &db,
            profile.id,
            "explicit",
            "勇气",
            1,
            chrono::NaiveDateTime::default(),
        )
        .await,
        Err(a4n_db::character::CharacterDbError::InvalidState { .. })
    ));
    assert!(matches!(
        a4n_db::character::rollback_profile_to_chapter(&db, profile.id, 0).await,
        Err(a4n_db::character::CharacterDbError::InvalidState { .. })
    ));
    assert!(
        a4n_db::character::profile_record_by_id(&db, profile.id)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn project_lifecycle_shared_writer_lock_serializes_reset_gate() {
    let db = connect_generation_test_database().await;
    let suffix = Uuid::new_v4().simple().to_string();
    let user = a4n_db::auth::create_user_summary(
        &db,
        &format!("generation_gate_lock_{suffix}"),
        &format!("generation_gate_lock_{suffix}@example.invalid"),
        "generation-test-password",
        "user",
    )
    .await
    .unwrap();
    let project = a4n_db::project::create_project_record(
        &db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: user.id,
            title: format!("generation gate lock {suffix}"),
            description: String::new(),
            project_type: "novel_long".to_string(),
        },
    )
    .await
    .unwrap();
    let tx = db.begin().await.unwrap();
    a4n_db::generation::require_project_owner_lifecycle_active(&tx, project.id)
        .await
        .unwrap();

    let gate_db = db.clone();
    let mut gate_task = tokio::spawn(async move {
        begin_project_lifecycle_gate(
            &gate_db,
            project.id,
            user.id,
            ProjectLifecycleOperation::Reset,
        )
        .await
    });
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(200), &mut gate_task)
            .await
            .is_err()
    );

    tx.commit().await.unwrap();
    let claim = tokio::time::timeout(std::time::Duration::from_secs(5), gate_task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(claim.state, LifecycleGateClaimState::Started);
}

fn reservation_input(
    user_id: i64,
    project_id: i64,
    start_request_id: String,
) -> ReserveGenerationTaskInput {
    ReserveGenerationTaskInput {
        initiator_package_id: None,
        requested_by_user_id: user_id,
        start_request_id,
        business_key_json: json!({
            "version": 1,
            "project_id": project_id,
            "operation": "generation-persistence-test"
        }),
        input_fingerprint_json: json!({"prompt": "真实 PostgreSQL reservation"}),
        task_kind: TaskKind::TextGeneration,
        priority: TaskPriority::High,
        delivery_mode: GenerationDeliveryMode::Stream,
        batch_policy: None,
        project_id: Some(project_id),
        root_project_id: None,
        source_snapshot_id: None,
        task_scope: Some("generation_persistence_test".to_string()),
        workflow_run_id: None,
        generation_run_id: None,
        target: None,
        root_task_id: None,
        parent_task_id: None,
        item_key: None,
        retry_of_task_id: None,
    }
}

fn list_reservation_input(
    user_id: i64,
    project_id: i64,
    operation: &str,
) -> ReserveGenerationTaskInput {
    let mut input = reservation_input(user_id, project_id, Uuid::new_v4().to_string());
    input.business_key_json = json!({
        "version": 1,
        "project_id": project_id,
        "operation": operation,
    });
    input.input_fingerprint_json = json!({"prompt": operation});
    input
}

#[cfg(feature = "manga-workflow")]
#[tokio::test]
async fn manga_workflow_registration_keeps_task_ownership_across_disconnects() {
    use a4n_db::{
        generation::PersistGenerationLifecycleInput,
        manga::begin_manga_pipeline_workflow,
        workflow::{
            UpsertWorkflowCheckpointInput, upsert_workflow_checkpoint, workflow_run_model_by_id,
        },
    };
    use a4n_service_protocol::{
        FailedEvent, GenerationError, GenerationErrorCode, GenerationTargetRef,
    };

    let db = connect_test_database().await;
    a4n_db::package::ensure_host_package_states(&db, &["manga".into()])
        .await
        .unwrap();
    let user = a4n_db::auth::create_user_summary(
        &db,
        "manga-registration",
        "manga-registration@example.invalid",
        "fixture-password",
        "user",
    )
    .await
    .unwrap();
    let project = a4n_db::project::create_project_record(
        &db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: user.id,
            title: "Manga workflow registration".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let now = Utc::now().naive_utc();
    let chapter = chapter::ActiveModel {
        project_id: Set(project.id),
        chapter_number: Set(1),
        title: Set(Some("第一章".into())),
        content: Set("章节正文".into()),
        word_count: Set(4),
        status: Set(chapter::STATUS_IMPORTED.into()),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&db)
    .await
    .unwrap();

    let start_task = async |operation: &str| {
        let mut input = list_reservation_input(user.id, project.id, operation);
        input.task_kind = TaskKind::MangaGeneration;
        input.task_scope = Some("manga_pipeline".into());
        input.target = Some(GenerationTargetRef {
            kind: "manga_pipeline".into(),
            id: format!("chapter:{}", chapter.id),
            revision: None,
        });
        let reserved = reserve_generation_task(&db, input).await.unwrap();
        let mut snapshot = reserved.task.public_snapshot.unwrap();
        snapshot.covers_through_sequence += 1;
        snapshot.status = GenerationTaskStatus::Running;
        persist_generation_status_changed(
            &db,
            PersistGenerationLifecycleInput {
                task_id: snapshot.task_id.clone(),
                attempt: snapshot.attempt,
                expected_checkpoint_revision: reserved.task.checkpoint.checkpoint_revision,
                expected_status: GenerationTaskStatus::Reserved,
                public_snapshot: snapshot.clone(),
            },
        )
        .await
        .unwrap();
        snapshot.task_id
    };
    let begin = async |task_id: &str, fingerprint, resume| {
        begin_manga_pipeline_workflow(
            &db,
            user.id,
            project.id,
            chapter.id,
            fingerprint,
            task_id,
            resume,
        )
        .await
    };
    let fingerprint = json!({"source": "original"});
    let changed = json!({"source": "changed"});
    let first_task = start_task("manga-first-stage").await;
    let second_task = start_task("manga-another-stage").await;
    let (left, right) = tokio::join!(
        begin(&first_task, fingerprint.clone(), false),
        begin(&second_task, changed.clone(), false),
    );
    let (run_id, active_task, waiting_task, fingerprint) = match (left, right) {
        (Ok(id), Err(a4n_error::AppError::InvalidState { .. })) => {
            (id, &first_task, &second_task, fingerprint)
        }
        (Err(a4n_error::AppError::InvalidState { .. }), Ok(id)) => {
            (id, &second_task, &first_task, changed)
        }
        other => panic!("one task must own the chapter: {other:?}"),
    };
    assert_eq!(
        begin(active_task, fingerprint.clone(), false)
            .await
            .unwrap(),
        run_id
    );
    upsert_workflow_checkpoint(
        &a4n_db::DbHandle::new(std::sync::Arc::new(db.clone())),
        UpsertWorkflowCheckpointInput {
            workflow_run_id: run_id,
            step_key: "completed-manga-call".into(),
            step_order: 1,
            status: WORKFLOW_STATUS_COMPLETED.into(),
            input_fingerprint_sha256: None,
            input_fingerprint_json: None,
            checkpoint_json: Some(json!({"saved": true})),
            artifacts_json: None,
            generation_run_ids_json: None,
            error_message: None,
            completed: true,
        },
    )
    .await
    .unwrap();

    // The Worker committed its queue binding, but Control never received the response.
    let stored = load_generation_task(&db, active_task).await.unwrap();
    assert_eq!(stored.checkpoint.workflow_run_id, None);
    let mut snapshot = stored.public_snapshot.unwrap();
    snapshot.covers_through_sequence += 1;
    snapshot.status = GenerationTaskStatus::Failed;
    snapshot.terminal_event = Some(GenerationTaskEvent {
        schema_version: GENERATION_EVENT_SCHEMA_VERSION,
        task_id: snapshot.task_id.clone(),
        attempt: snapshot.attempt,
        sequence: snapshot.covers_through_sequence,
        emitted_at_ms: snapshot.updated_at_ms,
        event: GenerationEvent::Failed(FailedEvent {
            error: GenerationError {
                code: GenerationErrorCode::registered("provider_job_failed").unwrap(),
                message: "Worker response lost".into(),
                retryable: true,
                stage_code: "manga_pipeline".into(),
                trace_id: None,
                source_error: None,
            },
            draft_disposition: DraftDisposition::RetainedUntilExpiry,
            batch_summary: None,
        }),
    });
    persist_generation_terminal(
        &db,
        PersistGenerationLifecycleInput {
            task_id: active_task.clone(),
            attempt: snapshot.attempt,
            expected_checkpoint_revision: stored.checkpoint.checkpoint_revision,
            expected_status: GenerationTaskStatus::Running,
            public_snapshot: snapshot,
        },
    )
    .await
    .unwrap();
    let failed = workflow_run_model_by_id(&db, run_id).await.unwrap();
    assert_eq!(failed.status, WORKFLOW_STATUS_FAILED);
    assert!(failed.can_resume && failed.active_task_id.is_none());
    assert!(begin(active_task, fingerprint.clone(), true).await.is_err());
    assert!(
        begin(waiting_task, json!({"source": "mismatch"}), true)
            .await
            .is_err()
    );
    assert_eq!(
        begin(waiting_task, fingerprint.clone(), true)
            .await
            .unwrap(),
        run_id
    );
    let resumed = workflow_run_model_by_id(&db, run_id).await.unwrap();
    assert_eq!(
        resumed.active_task_id.as_deref(),
        Some(waiting_task.as_str())
    );
    assert_eq!(resumed.status, "running");
    let queued = task_queue::Entity::find_by_id(waiting_task.clone())
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(queued.workflow_run_id, Some(run_id));

    mark_workflow_status(&db, run_id, "interrupted", true, Some("Worker stopped"))
        .await
        .unwrap();
    let restart_task = start_task("manga-restart-stage").await;
    let restarted = begin(&restart_task, fingerprint, false).await.unwrap();
    assert_ne!(restarted, run_id);
    assert_eq!(
        workflow_run_model_by_id(&db, run_id).await.unwrap().status,
        "superseded"
    );
}

#[tokio::test]
async fn generation_initiator_is_atomic_immutable_and_fenced_on_reuse_and_lineage() {
    use a4n_db::generation::generation_task_initiator_package_id;
    let db = connect_generation_test_database().await;
    let user =
        a4n_db::auth::create_user_summary(&db, "origin", "origin@example.invalid", "test", "user")
            .await
            .unwrap();
    let project = a4n_db::project::create_project_record(
        &db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: user.id,
            title: "origin".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let mut input = reservation_input(user.id, project.id, Uuid::new_v4().to_string());
    input.initiator_package_id = Some("agent".into());
    let reserved = reserve_generation_task(&db, input.clone()).await.unwrap();
    let task_id = &reserved.task.checkpoint.task_id;
    assert_eq!(
        reserved.task.checkpoint.initiator_package_id.as_deref(),
        Some("agent")
    );
    assert_eq!(
        generation_task_initiator_package_id(&db, task_id, 1)
            .await
            .unwrap()
            .as_deref(),
        Some("agent")
    );
    assert!(
        generation_task_initiator_package_id(&db, task_id, 2)
            .await
            .is_err()
    );
    assert!(
        !reserve_generation_task(&db, input.clone())
            .await
            .unwrap()
            .created
    );
    let mut wrong_source = input.clone();
    wrong_source.initiator_package_id = None;
    assert!(
        reserve_generation_task(&db, wrong_source.clone())
            .await
            .is_err()
    );
    wrong_source.start_request_id = Uuid::new_v4().to_string();
    assert!(reserve_generation_task(&db, wrong_source).await.is_err());
    let mut child = list_reservation_input(user.id, project.id, "origin-child");
    child.root_task_id = Some(task_id.clone());
    child.parent_task_id = Some(task_id.clone());
    child.item_key = Some("child".into());
    assert!(reserve_generation_task(&db, child.clone()).await.is_err());
    child.initiator_package_id = Some("agent".into());
    assert_eq!(
        reserve_generation_task(&db, child)
            .await
            .unwrap()
            .task
            .checkpoint
            .initiator_package_id
            .as_deref(),
        Some("agent")
    );
    interrupt_generation_task(&db, task_id).await;
    let mut retry = input.clone();
    retry.start_request_id = Uuid::new_v4().to_string();
    retry.retry_of_task_id = Some(task_id.clone());
    retry.initiator_package_id = None;
    assert!(reserve_generation_task(&db, retry.clone()).await.is_err());
    retry.initiator_package_id = Some("agent".into());
    assert_eq!(
        reserve_generation_task(&db, retry)
            .await
            .unwrap()
            .task
            .checkpoint
            .initiator_package_id
            .as_deref(),
        Some("agent")
    );
    let ordinary = reserve_generation_task(
        &db,
        list_reservation_input(user.id, project.id, "ordinary-origin"),
    )
    .await
    .unwrap();
    assert_eq!(ordinary.task.checkpoint.initiator_package_id, None);
    assert!(db.execute(Statement::from_sql_and_values(DbBackend::Postgres,
        "UPDATE generation_task_checkpoint SET initiator_package_id = 'agent' WHERE task_id = $1",
        [ordinary.task.checkpoint.task_id.clone().into()])).await.is_err());
    assert!(
        db.execute(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE generation_task_checkpoint SET initiator_package_id = NULL WHERE task_id = $1",
            [task_id.clone().into()]
        ))
        .await
        .is_err()
    );
    assert_eq!(
        generation_task_initiator_package_id(&db, task_id, 1)
            .await
            .unwrap()
            .as_deref(),
        Some("agent")
    );
}

async fn interrupt_generation_task(db: &DatabaseConnection, task_id: &str) {
    let loaded = load_generation_task(db, task_id).await.unwrap();
    let mut snapshot = loaded.public_snapshot.unwrap();
    snapshot.covers_through_sequence += 1;
    snapshot.status = GenerationTaskStatus::Interrupted;
    snapshot.updated_at_ms = Utc::now().timestamp_millis();
    snapshot.terminal_event = Some(GenerationTaskEvent {
        schema_version: GENERATION_EVENT_SCHEMA_VERSION,
        task_id: snapshot.task_id.clone(),
        attempt: snapshot.attempt,
        sequence: snapshot.covers_through_sequence,
        emitted_at_ms: snapshot.updated_at_ms,
        event: GenerationEvent::Interrupted(InterruptedEvent {
            reason: InterruptionReason::HostRestartRecovery,
            retryable: true,
            draft_disposition: DraftDisposition::RetainedUntilExpiry,
            summary: Some("generation list authorization test".to_string()),
            batch_summary: None,
        }),
    });
    persist_generation_terminal(
        db,
        a4n_db::generation::PersistGenerationLifecycleInput {
            task_id: snapshot.task_id.clone(),
            attempt: snapshot.attempt,
            expected_checkpoint_revision: loaded.checkpoint.checkpoint_revision,
            expected_status: GenerationTaskStatus::Reserved,
            public_snapshot: snapshot,
        },
    )
    .await
    .unwrap();
}

async fn set_generation_task_requester(
    db: &DatabaseConnection,
    task_id: &str,
    requested_by_user_id: i64,
) {
    db.execute(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "UPDATE generation_task_checkpoint SET requested_by_user_id = $2 WHERE task_id = $1",
        [task_id.to_string().into(), requested_by_user_id.into()],
    ))
    .await
    .unwrap();
}

#[tokio::test]
async fn generation_reservation_resolves_derived_project_root() {
    let db = connect_generation_test_database().await;
    let suffix = Uuid::new_v4().simple().to_string();
    let user = a4n_db::auth::create_user_summary(
        &db,
        &format!("generation_derived_{suffix}"),
        &format!("generation_derived_{suffix}@example.invalid"),
        "generation-test-password",
        "user",
    )
    .await
    .unwrap();
    let root = a4n_db::project::create_project_record(
        &db,
        a4n_db::project::CreateProjectRecordInput {
            user_id: user.id,
            title: format!("generation derived root {suffix}"),
            description: String::new(),
            project_type: "novel_long".to_string(),
        },
    )
    .await
    .unwrap();
    let now = Utc::now().naive_utc();
    let chapter = chapter::ActiveModel {
        project_id: Set(root.id),
        chapter_number: Set(1),
        title: Set(Some("第一章".to_string())),
        content: Set("章节正文".to_string()),
        word_count: Set(4),
        status: Set(chapter::STATUS_IMPORTED.to_string()),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&db)
    .await
    .unwrap();
    let derived = a4n_db::project::create_derived_project_record(
        &db,
        user.id,
        a4n_db::project::CreateDerivedProjectParams {
            root_project_id: root.id,
            derived_kind: a4n_db::project::PROJECT_KIND_VIDEO.to_string(),
            title: format!("generation derived video {suffix}"),
            description: String::new(),
            chapter_scope: a4n_db::project::DerivedChapterScope {
                start_chapter: 1,
                end_chapter: 1,
            },
        },
    )
    .await
    .unwrap();

    let reserved = reserve_generation_task(
        &db,
        reservation_input(user.id, derived.id, Uuid::new_v4().to_string()),
    )
    .await
    .unwrap();
    let task_id = reserved.task.checkpoint.task_id.clone();
    assert_eq!(reserved.task.checkpoint.project_id, Some(derived.id));
    assert_eq!(reserved.task.checkpoint.root_project_id, Some(root.id));
    let snapshot = reserved.task.public_snapshot.unwrap();
    assert_eq!(snapshot.started.project_id, Some(derived.id));
    assert_eq!(snapshot.started.root_project_id, Some(root.id));

    let workflow_input = UpsertWorkflowRunInput {
        business_key: format!(
            "video_prompt:video_prompts:{}:{}:storyboard",
            derived.id, chapter.id
        ),
        workflow_kind: "video_prompts".to_string(),
        project_id: Some(derived.id),
        root_project_id: Some(root.id),
        source_snapshot_id: None,
        scope_table: Some("chapter".to_string()),
        scope_id: Some(chapter.id),
        chapter_id: Some(chapter.id),
        mode: Some("storyboard".to_string()),
        input_fingerprint_json: Some(json!({ "version": 1 })),
        status: "running".to_string(),
        current_step_key: Some("video_prompts".to_string()),
        active_task_id: Some(task_id.clone()),
        can_resume: false,
        resume_block_reason: None,
        error_message: None,
    };
    let workflow = claim_exclusive_workflow_run(
        &db,
        ClaimExclusiveWorkflowRunInput {
            run: workflow_input.clone(),
            resume_from_task_id: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(workflow.root_project_id, Some(root.id));
    assert_eq!(workflow.active_task_id.as_deref(), Some(task_id.as_str()));
    let queue_task = task_queue::Entity::find_by_id(task_id.clone())
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(queue_task.root_project_id, Some(root.id));
    assert_eq!(queue_task.workflow_run_id, Some(workflow.id));
    let bound_task = load_generation_task(&db, &task_id).await.unwrap();
    assert_eq!(bound_task.checkpoint.workflow_run_id, Some(workflow.id));
    assert_eq!(
        bound_task.public_snapshot.unwrap().started.workflow_run_id,
        Some(workflow.id)
    );

    let mut unlinked_task: task_queue::ActiveModel = queue_task.into();
    unlinked_task.workflow_run_id = Set(None);
    unlinked_task.update(&db).await.unwrap();
    let tx = db.begin().await.unwrap();
    bind_generation_task_to_workflow(&tx, &task_id, workflow.id)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let repaired_task = task_queue::Entity::find_by_id(task_id.clone())
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(repaired_task.workflow_run_id, Some(workflow.id));

    mark_workflow_status(&db, workflow.id, WORKFLOW_STATUS_COMPLETED, false, None)
        .await
        .unwrap();
    let next_workflow = claim_exclusive_workflow_run(
        &db,
        ClaimExclusiveWorkflowRunInput {
            run: workflow_input.clone(),
            resume_from_task_id: None,
        },
    )
    .await
    .unwrap();
    assert_ne!(next_workflow.id, workflow.id);
    let queue_task = task_queue::Entity::find_by_id(task_id.clone())
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(queue_task.root_project_id, Some(root.id));
    assert_eq!(queue_task.workflow_run_id, Some(next_workflow.id));

    mark_workflow_status(
        &db,
        next_workflow.id,
        WORKFLOW_STATUS_FAILED,
        true,
        Some("retry test"),
    )
    .await
    .unwrap();
    interrupt_generation_task(&db, &task_id).await;
    let mut retry_input = reservation_input(user.id, derived.id, Uuid::new_v4().to_string());
    retry_input.retry_of_task_id = Some(task_id.clone());
    let retry = reserve_generation_task(&db, retry_input).await.unwrap();
    let retry_task_id = retry.task.checkpoint.task_id;
    let mut retry_workflow_input = workflow_input;
    retry_workflow_input.active_task_id = Some(retry_task_id.clone());
    let resumed = claim_exclusive_workflow_run(
        &db,
        ClaimExclusiveWorkflowRunInput {
            run: retry_workflow_input,
            resume_from_task_id: Some(task_id.clone()),
        },
    )
    .await
    .unwrap();
    assert_eq!(resumed.id, next_workflow.id);
    assert_eq!(
        resumed.active_task_id.as_deref(),
        Some(retry_task_id.as_str())
    );
    let retry_queue_task = task_queue::Entity::find_by_id(retry_task_id)
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(retry_queue_task.workflow_run_id, Some(next_workflow.id));

    let mut mismatched = reservation_input(user.id, derived.id, Uuid::new_v4().to_string());
    mismatched.root_project_id = Some(derived.id);
    let error = reserve_generation_task(&db, mismatched).await.unwrap_err();
    assert!(matches!(
        error,
        GenerationTaskPersistenceError::InvalidArgument(message)
            if message.contains("规范 root")
    ));
}

#[tokio::test]
async fn generation_persistence_reservation_lease_checkpoint_and_gate_use_postgres() {
    let db = connect_generation_test_database().await;
    let suffix = Uuid::new_v4().simple().to_string();
    let user = a4n_db::auth::create_user_summary(
        &db,
        &format!("generation_{suffix}"),
        &format!("generation_{suffix}@example.invalid"),
        "generation-test-password",
        "user",
    )
    .await
    .unwrap();
    let project = a4n_db::project::create_canvas_project_record(
        &db,
        user.id,
        a4n_db::project::CreateCanvasProjectParams {
            title: format!("generation persistence {suffix}"),
            description: String::new(),
        },
    )
    .await
    .unwrap();

    let start_request_id = Uuid::new_v4().to_string();
    let input = reservation_input(user.id, project.id, start_request_id.clone());
    let first = reserve_generation_task(&db, input.clone()).await.unwrap();
    assert!(first.created);
    assert_eq!(first.task.checkpoint.status, "reserved");
    assert_eq!(first.task.checkpoint.covers_through_sequence, 1);
    assert_eq!(first.task.checkpoint.reserved_through_sequence, 257);
    assert!(matches!(
        first.queue_task.status,
        a4n_queue::priority::TaskStatus::Pending
    ));

    let second = reserve_generation_task(&db, input.clone()).await.unwrap();
    assert!(!second.created);
    assert_eq!(
        second.task.checkpoint.task_id,
        first.task.checkpoint.task_id
    );

    let alias = reservation_input(user.id, project.id, Uuid::new_v4().to_string());
    let aliased = reserve_generation_task(&db, alias).await.unwrap();
    assert!(!aliased.created);
    let mappings = generation_start_request::Entity::find()
        .filter(generation_start_request::Column::TaskId.eq(first.task.checkpoint.task_id.clone()))
        .all(&db)
        .await
        .unwrap();
    assert_eq!(mappings.len(), 2);

    let lease = extend_generation_sequence_lease(
        &db,
        &first.task.checkpoint.task_id,
        first.task.checkpoint.checkpoint_revision,
        first.task.checkpoint.reserved_through_sequence,
    )
    .await
    .unwrap();
    assert_eq!(lease.checkpoint_revision, 2);
    assert_eq!(lease.reserved_through_sequence, 513);

    let mut snapshot = first.task.public_snapshot.clone().unwrap();
    snapshot.updated_at_ms = Utc::now().timestamp_millis();
    let execution = json!({"cursor": "opaque", "page": 1});
    let checkpoint = persist_generation_checkpoint(
        &db,
        PersistGenerationCheckpointInput {
            task_id: first.task.checkpoint.task_id.clone(),
            attempt: 1,
            expected_checkpoint_revision: lease.checkpoint_revision,
            public_snapshot: snapshot.clone(),
            step_key: Some("provider_wait".to_string()),
            call_key: Some("call-1".to_string()),
            provider_kind: Some("video".to_string()),
            provider_model: Some("test".to_string()),
            provider_job_id: Some("job-1".to_string()),
            provider_idempotency_key_sha256: Some("a".repeat(64)),
            resume_metadata_version: Some(1),
            execution_checkpoint_json: Some(execution.clone()),
        },
    )
    .await
    .unwrap();
    assert_eq!(checkpoint.checkpoint_revision, 3);
    assert_eq!(checkpoint.reserved_through_sequence, 513);

    let stale = persist_generation_checkpoint(
        &db,
        PersistGenerationCheckpointInput {
            task_id: first.task.checkpoint.task_id.clone(),
            attempt: 1,
            expected_checkpoint_revision: lease.checkpoint_revision,
            public_snapshot: snapshot,
            step_key: None,
            call_key: None,
            provider_kind: None,
            provider_model: None,
            provider_job_id: None,
            provider_idempotency_key_sha256: None,
            resume_metadata_version: None,
            execution_checkpoint_json: None,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(
        stale,
        GenerationTaskPersistenceError::CheckpointConflict
    ));

    let loaded = load_generation_task(&db, &first.task.checkpoint.task_id)
        .await
        .unwrap();
    assert_eq!(loaded.checkpoint.provider_job_id.as_deref(), Some("job-1"));
    assert_eq!(
        loaded.checkpoint.execution_checkpoint_sha256.as_deref(),
        Some(canonical_json_sha256(&execution).unwrap().as_str())
    );
    assert_eq!(loaded.checkpoint.execution_checkpoint_json, Some(execution));
    let mut running_snapshot = loaded.public_snapshot.unwrap();
    assert_eq!(running_snapshot.status, GenerationTaskStatus::Reserved);
    running_snapshot.covers_through_sequence += 1;
    running_snapshot.status = GenerationTaskStatus::Running;
    running_snapshot.updated_at_ms = Utc::now().timestamp_millis();
    persist_generation_status_changed(
        &db,
        a4n_db::generation::PersistGenerationLifecycleInput {
            task_id: running_snapshot.task_id.clone(),
            attempt: running_snapshot.attempt,
            expected_checkpoint_revision: loaded.checkpoint.checkpoint_revision,
            expected_status: GenerationTaskStatus::Reserved,
            public_snapshot: running_snapshot,
        },
    )
    .await
    .unwrap();
    let running_queue = task_queue::Entity::find_by_id(first.task.checkpoint.task_id.clone())
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(running_queue.status, "running");
    assert!(running_queue.started_at.is_some());
    let claim =
        begin_project_lifecycle_gate(&db, project.id, user.id, ProjectLifecycleOperation::Reset)
            .await
            .unwrap();
    assert!(matches!(claim.state, LifecycleGateClaimState::Started));
    let blocked = reserve_generation_task(
        &db,
        reservation_input(user.id, project.id, Uuid::new_v4().to_string()),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        blocked,
        GenerationTaskPersistenceError::Rejected {
            code: "generation_owner_lifecycle_blocked",
            ..
        }
    ));
    restore_project_lifecycle_gate(&db, project.id, ProjectLifecycleOperation::Reset)
        .await
        .unwrap();

    let loaded = load_generation_task(&db, &first.task.checkpoint.task_id)
        .await
        .unwrap();
    let mut terminal_snapshot = loaded.public_snapshot.unwrap();
    terminal_snapshot.covers_through_sequence += 1;
    terminal_snapshot.status = GenerationTaskStatus::Interrupted;
    terminal_snapshot.updated_at_ms = Utc::now().timestamp_millis();
    terminal_snapshot.terminal_event = Some(GenerationTaskEvent {
        schema_version: GENERATION_EVENT_SCHEMA_VERSION,
        task_id: terminal_snapshot.task_id.clone(),
        attempt: terminal_snapshot.attempt,
        sequence: terminal_snapshot.covers_through_sequence,
        emitted_at_ms: terminal_snapshot.updated_at_ms,
        event: GenerationEvent::Interrupted(InterruptedEvent {
            reason: InterruptionReason::HostRestartRecovery,
            retryable: true,
            draft_disposition: DraftDisposition::RetainedUntilExpiry,
            summary: Some("TTL persistence test".to_string()),
            batch_summary: None,
        }),
    });
    let terminal_hash =
        canonical_json_sha256(&serde_json::to_value(&terminal_snapshot).unwrap()).unwrap();
    let terminal = persist_generation_terminal(
        &db,
        a4n_db::generation::PersistGenerationLifecycleInput {
            task_id: terminal_snapshot.task_id.clone(),
            attempt: terminal_snapshot.attempt,
            expected_checkpoint_revision: loaded.checkpoint.checkpoint_revision,
            expected_status: GenerationTaskStatus::Running,
            public_snapshot: terminal_snapshot,
        },
    )
    .await
    .unwrap();
    let interrupted_queue = task_queue::Entity::find_by_id(first.task.checkpoint.task_id.clone())
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(interrupted_queue.status, "interrupted");
    assert_eq!(
        interrupted_queue.error_message.as_deref(),
        Some("TTL persistence test")
    );
    db.execute(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "UPDATE generation_task_checkpoint SET expires_at = NOW() WHERE task_id = $1",
        [first.task.checkpoint.task_id.clone().into()],
    ))
    .await
    .unwrap();
    assert_eq!(
        expire_generation_snapshot_bodies(&db, 100).await.unwrap(),
        1
    );
    let expired = load_generation_task(&db, &first.task.checkpoint.task_id)
        .await
        .unwrap();
    assert!(expired.public_snapshot.is_none());
    assert_eq!(
        expired.checkpoint.public_snapshot_sha256,
        Some(terminal_hash)
    );
    assert_eq!(
        expired.checkpoint.checkpoint_revision,
        terminal.checkpoint_revision + 1
    );
    assert!(
        generation_start_request::Entity::find()
            .filter(
                generation_start_request::Column::TaskId.eq(first.task.checkpoint.task_id.clone())
            )
            .all(&db)
            .await
            .unwrap()
            .len()
            == 2
    );
    assert!(
        a4n_db_models::models::task::task_queue::Entity::find_by_id(first.task.checkpoint.task_id)
            .one(&db)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(
        expire_generation_snapshot_bodies(&db, 100).await.unwrap(),
        0
    );
}

#[tokio::test]
async fn generation_cancel_batch_updates_checkpoints_and_queue_rows() {
    let db = connect_generation_test_database().await;
    let suffix = Uuid::new_v4().simple().to_string();
    let user = a4n_db::auth::create_user_summary(
        &db,
        &format!("cancel_batch_{suffix}"),
        &format!("cancel_batch_{suffix}@example.invalid"),
        "generation-test-password",
        "user",
    )
    .await
    .unwrap();
    let project = a4n_db::project::create_canvas_project_record(
        &db,
        user.id,
        a4n_db::project::CreateCanvasProjectParams {
            title: format!("generation cancel batch {suffix}"),
            description: String::new(),
        },
    )
    .await
    .unwrap();

    let mut reservations = Vec::new();
    for operation in ["cancel-batch-a", "cancel-batch-b"] {
        let reserved =
            reserve_generation_task(&db, list_reservation_input(user.id, project.id, operation))
                .await
                .unwrap();
        reservations.push((
            reserved.task.checkpoint.task_id,
            reserved.task.checkpoint.checkpoint_revision,
            reserved.task.public_snapshot.unwrap(),
        ));
    }
    reservations.sort_by(|left, right| left.0.cmp(&right.0));

    let expected_revisions = reservations
        .iter()
        .map(|(task_id, revision, snapshot)| {
            let mut snapshot = snapshot.clone();
            snapshot.covers_through_sequence += 1;
            snapshot.status = GenerationTaskStatus::Cancelling;
            snapshot.cancel_reason = Some(a4n_service_protocol::CancellationReason::UserRequested);
            snapshot.updated_at_ms = Utc::now().timestamp_millis();
            (
                task_id.clone(),
                *revision,
                a4n_db::generation::PersistGenerationLifecycleInput {
                    task_id: task_id.clone(),
                    attempt: snapshot.attempt,
                    expected_checkpoint_revision: *revision,
                    expected_status: GenerationTaskStatus::Reserved,
                    public_snapshot: snapshot,
                },
            )
        })
        .collect::<Vec<_>>();
    let inputs = expected_revisions
        .iter()
        .map(|(_, _, input)| input.clone())
        .collect::<Vec<_>>();

    let persisted = persist_generation_cancel_requested_batch(&db, inputs)
        .await
        .unwrap();
    assert_eq!(persisted.len(), expected_revisions.len());
    for ((task_id, revision, _), persisted) in expected_revisions.iter().zip(persisted) {
        assert_eq!(persisted.checkpoint_revision, revision + 1);
        let loaded = load_generation_task(&db, task_id).await.unwrap();
        assert_eq!(loaded.checkpoint.status, "cancelling");
        assert_eq!(loaded.checkpoint.checkpoint_revision, revision + 1);
        let queue = task_queue::Entity::find_by_id(task_id.clone())
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(queue.status, "running");
        assert!(queue.completed_at.is_none());
    }
}

#[tokio::test]
async fn generation_task_tree_ttl_waits_for_descendants_and_audit_before_deleting() {
    let db = connect_generation_test_database().await;
    let suffix = Uuid::new_v4().simple().to_string();
    let user = a4n_db::auth::create_user_summary(
        &db,
        &format!("tree_{suffix}"),
        &format!("tree_{suffix}@example.invalid"),
        "generation-test-password",
        "user",
    )
    .await
    .unwrap();
    let project = a4n_db::project::create_canvas_project_record(
        &db,
        user.id,
        a4n_db::project::CreateCanvasProjectParams {
            title: format!("generation tree {suffix}"),
            description: String::new(),
        },
    )
    .await
    .unwrap();

    let root = reserve_generation_task(
        &db,
        reservation_input(user.id, project.id, Uuid::new_v4().to_string()),
    )
    .await
    .unwrap();
    let root_task_id = root.task.checkpoint.task_id.clone();
    let mut child_input = reservation_input(user.id, project.id, Uuid::new_v4().to_string());
    child_input.business_key_json = json!({
        "version": 1,
        "project_id": project.id,
        "operation": "generation-persistence-child"
    });
    child_input.input_fingerprint_json = json!({"prompt": "child"});
    child_input.root_task_id = Some(root_task_id.clone());
    child_input.parent_task_id = Some(root_task_id.clone());
    child_input.item_key = Some("child-1".to_string());
    let child = reserve_generation_task(&db, child_input).await.unwrap();
    let child_task_id = child.task.checkpoint.task_id.clone();

    db.execute(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "INSERT INTO task_dependency (task_id, depends_on_task_id) VALUES ($1, $2)",
        [child_task_id.clone().into(), root_task_id.clone().into()],
    ))
    .await
    .unwrap();
    db.execute(Statement::from_sql_and_values(
        DbBackend::Postgres,
        r#"
UPDATE generation_task_checkpoint
SET status = 'completed',
    created_at = NOW() - INTERVAL '3 hours',
    updated_at = NOW() - INTERVAL '2 hours',
    expires_at = CASE WHEN task_id = $1 THEN NOW() - INTERVAL '1 hour' ELSE NOW() + INTERVAL '1 day' END
WHERE task_id IN ($1, $2)
"#,
        [root_task_id.clone().into(), child_task_id.clone().into()],
    ))
    .await
    .unwrap();
    db.execute(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "UPDATE task_queue SET status = 'completed', completed_at = NOW() WHERE id IN ($1, $2)",
        [root_task_id.clone().into(), child_task_id.clone().into()],
    ))
    .await
    .unwrap();

    // root 已到期但 child 仍保留，整棵树不能提前删。
    assert_eq!(
        purge_expired_generation_task_trees(&db, 100).await.unwrap(),
        0
    );
    assert!(
        task_queue::Entity::find_by_id(root_task_id.clone())
            .one(&db)
            .await
            .unwrap()
            .is_some()
    );

    db.execute(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "UPDATE generation_task_checkpoint SET expires_at = NOW() - INTERVAL '1 hour' WHERE task_id IN ($1, $2)",
        [root_task_id.clone().into(), child_task_id.clone().into()],
    ))
    .await
    .unwrap();
    let audit = insert_generation_artifact_unbind_intent(
        &db,
        format!("generation-tree-audit-{suffix}"),
        &GenerationCleanupScope {
            requested_by_user_id: user.id,
            project_id: Some(project.id),
            task_id: child_task_id.clone(),
            attempt: 1,
        },
        GenerationArtifactUnbindPayload {
            version: 1,
            artifact_id: "artifact-tree".to_string(),
            revision: "revision-1".to_string(),
        },
    )
    .await
    .unwrap();

    // cleanup 审计未满 30 天时仍不能删除。
    assert_eq!(
        purge_expired_generation_task_trees(&db, 100).await.unwrap(),
        0
    );
    assert!(
        generation_start_request::Entity::find()
            .filter(generation_start_request::Column::TaskId.eq(child_task_id.clone()))
            .one(&db)
            .await
            .unwrap()
            .is_some()
    );

    db.execute(Statement::from_sql_and_values(
        DbBackend::Postgres,
        r#"
UPDATE project_cleanup_outbox
SET status = 'completed',
    outcome = 'unbound',
    completed_at = NOW() - INTERVAL '31 days',
    updated_at = NOW() - INTERVAL '31 days'
WHERE id = $1
"#,
        [audit.id.into()],
    ))
    .await
    .unwrap();
    assert_eq!(
        purge_expired_generation_task_trees(&db, 100).await.unwrap(),
        2
    );
    assert!(
        generation_start_request::Entity::find()
            .filter(
                generation_start_request::Column::TaskId
                    .is_in([root_task_id.clone(), child_task_id.clone()]),
            )
            .all(&db)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        task_dependency::Entity::find()
            .filter(task_dependency::Column::TaskId.eq(child_task_id.clone()))
            .one(&db)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        task_queue::Entity::find_by_id(root_task_id.clone())
            .one(&db)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        task_queue::Entity::find_by_id(child_task_id.clone())
            .one(&db)
            .await
            .unwrap()
            .is_none()
    );
    assert!(load_generation_task(&db, &root_task_id).await.is_err());
    assert!(load_generation_task(&db, &child_task_id).await.is_err());
    assert!(
        a4n_db_models::models::task::cleanup_outbox::Entity::find_by_id(audit.id)
            .one(&db)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn generation_task_lists_filter_access_before_cursor_and_limit() {
    let db = connect_generation_test_database().await;
    let suffix = Uuid::new_v4().simple().to_string();
    let owner = a4n_db::auth::create_user_summary(
        &db,
        &format!("list_owner_{suffix}"),
        &format!("list_owner_{suffix}@example.invalid"),
        "generation-test-password",
        "user",
    )
    .await
    .unwrap();
    let member = a4n_db::auth::create_user_summary(
        &db,
        &format!("list_member_{suffix}"),
        &format!("list_member_{suffix}@example.invalid"),
        "generation-test-password",
        "user",
    )
    .await
    .unwrap();
    let outsider = a4n_db::auth::create_user_summary(
        &db,
        &format!("list_outsider_{suffix}"),
        &format!("list_outsider_{suffix}@example.invalid"),
        "generation-test-password",
        "user",
    )
    .await
    .unwrap();
    let shared_project = a4n_db::project::create_canvas_project_record(
        &db,
        owner.id,
        a4n_db::project::CreateCanvasProjectParams {
            title: format!("generation list shared {suffix}"),
            description: String::new(),
        },
    )
    .await
    .unwrap();
    let private_project = a4n_db::project::create_canvas_project_record(
        &db,
        outsider.id,
        a4n_db::project::CreateCanvasProjectParams {
            title: format!("generation list private {suffix}"),
            description: String::new(),
        },
    )
    .await
    .unwrap();

    let now = Utc::now().naive_utc();
    project_member::ActiveModel {
        project_id: Set(shared_project.id),
        user_id: Set(member.id),
        role: Set("viewer".to_string()),
        invited_by_user_id: Set(owner.id),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&db)
    .await
    .unwrap();

    let visible_active = reserve_generation_task(
        &db,
        list_reservation_input(owner.id, shared_project.id, "active-visible"),
    )
    .await
    .unwrap();
    // reservation 写侧要求 root owner；这里仅改 checkpoint owner 来构造跨用户列表夹具，
    // 验证 list 查询不会把 task 行本身当成项目访问凭证。
    set_generation_task_requester(&db, &visible_active.task.checkpoint.task_id, member.id).await;
    let owner_active = reserve_generation_task(
        &db,
        list_reservation_input(owner.id, shared_project.id, "active-owner"),
    )
    .await
    .unwrap();
    let private_active = reserve_generation_task(
        &db,
        list_reservation_input(outsider.id, private_project.id, "active-private"),
    )
    .await
    .unwrap();
    set_generation_task_requester(&db, &private_active.task.checkpoint.task_id, member.id).await;

    let active = list_active_generation_task_checkpoints(&db, member.id, Some(shared_project.id))
        .await
        .unwrap();
    assert_eq!(active.items.len(), 1);
    assert_eq!(
        active.items[0].task_id,
        visible_active.task.checkpoint.task_id
    );
    assert!(
        !active
            .items
            .iter()
            .any(|item| item.task_id == owner_active.task.checkpoint.task_id)
    );
    assert!(
        !active
            .items
            .iter()
            .any(|item| item.task_id == private_active.task.checkpoint.task_id)
    );

    let mut history_ids = Vec::new();
    for operation in ["history-a", "history-b", "history-c"] {
        let task = reserve_generation_task(
            &db,
            list_reservation_input(owner.id, shared_project.id, operation),
        )
        .await
        .unwrap();
        set_generation_task_requester(&db, &task.task.checkpoint.task_id, member.id).await;
        history_ids.push(task.task.checkpoint.task_id.clone());
        interrupt_generation_task(&db, &task.task.checkpoint.task_id).await;
    }
    let private_history = reserve_generation_task(
        &db,
        list_reservation_input(outsider.id, private_project.id, "history-private"),
    )
    .await
    .unwrap();
    set_generation_task_requester(&db, &private_history.task.checkpoint.task_id, member.id).await;
    interrupt_generation_task(&db, &private_history.task.checkpoint.task_id).await;

    db.execute(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "UPDATE generation_task_checkpoint SET updated_at = NOW() WHERE task_id IN ($1, $2, $3)",
        history_ids
            .iter()
            .cloned()
            .map(Into::into)
            .collect::<Vec<_>>(),
    ))
    .await
    .unwrap();

    let first_page =
        list_generation_task_history_checkpoints(&db, member.id, Some(shared_project.id), 2, None)
            .await
            .unwrap();
    assert_eq!(first_page.items.len(), 2);
    assert!(first_page.has_more);
    assert!(first_page.items[0].updated_at >= first_page.items[1].updated_at);
    assert!(
        first_page
            .items
            .iter()
            .all(|item| history_ids.contains(&item.task_id))
    );
    assert!(
        !first_page
            .items
            .iter()
            .any(|item| item.task_id == private_history.task.checkpoint.task_id)
    );

    let cursor = GenerationTaskListCursor {
        updated_at_ms: first_page.items[1].updated_at.and_utc().timestamp_millis(),
        task_id: first_page.items[1].task_id.clone(),
    };
    let second_page = list_generation_task_history_checkpoints(
        &db,
        member.id,
        Some(shared_project.id),
        2,
        Some(cursor),
    )
    .await
    .unwrap();
    assert_eq!(second_page.items.len(), 1);
    assert!(!second_page.has_more);
    assert!(
        !first_page
            .items
            .iter()
            .any(|item| item.task_id == second_page.items[0].task_id)
    );
    assert!(history_ids.contains(&second_page.items[0].task_id));
}
