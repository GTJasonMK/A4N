use super::*;
use a4n_db::generation::{ReserveGenerationTaskInput, reserve_generation_task};
use a4n_queue::priority::{TaskKind, TaskPriority};
use a4n_service_protocol::GenerationDeliveryMode;
use std::sync::Arc;

#[tokio::test]
async fn cancellation_lookup_reaches_beyond_scan_page_and_fences_attempt_and_owner() {
    let db = Arc::new(a4n_migration::test_support::connect_test_database().await);
    let app = AgentApplication::new(a4n_db::DbHandle::new(db.clone()));
    a4n_db::package::ensure_host_package_states(db.as_ref(), &["ai-workflow".into()])
        .await
        .unwrap();
    let user = a4n_db::auth::create_user_summary(
        db.as_ref(),
        "cancel-test",
        "cancel@example.invalid",
        "test",
        "user",
    )
    .await
    .unwrap();
    let thread = agent::create_thread(
        db.as_ref(),
        AgentThreadCreateInput {
            owner_user_id: user.id,
            thread_kind: "subagent".into(),
            profile_id: "content_optimization".into(),
            title: None,
            project_id: None,
            resource_type: None,
            resource_id: None,
            canonical_binding_key: Some("cancel-test".into()),
            scope_json: json!({}),
            default_model_config_id: None,
            is_default: false,
        },
    )
    .await
    .unwrap();
    let (_, run, _) = agent::create_turn_with_run(
        db.as_ref(),
        AgentTurnInput {
            thread_id: thread.id,
            client_message_id: "cancel-test".into(),
            message: AgentMessageInput {
                thread_id: thread.id,
                turn_id: None,
                run_id: None,
                role: "user".into(),
                sender_kind: "user".into(),
                sender_thread_id: None,
                client_message_id: Some("cancel-test".into()),
                content: "测试取消".into(),
                status: "complete".into(),
                payload_json: None,
            },
            execution_mode: "autonomous".into(),
            model_override_json: None,
            budget_json: json!({}),
            runtime_snapshot_required: false,
            trigger: "user".into(),
            goal: None,
        },
    )
    .await
    .unwrap();
    let claimed = agent::claim_runnable_run(db.as_ref(), "cancel-worker")
        .await
        .unwrap()
        .unwrap();
    let mut owned = Vec::new();
    let mut unowned = String::new();
    for index in 0..34 {
        let task = reserve_generation_task(
            db.as_ref(),
            ReserveGenerationTaskInput {
                initiator_package_id: Some("agent".into()),
                requested_by_user_id: user.id,
                start_request_id: uuid::Uuid::new_v4().to_string(),
                business_key_json: json!({"version":1,"cancel_test":index}),
                input_fingerprint_json: json!({"cancel_test":index}),
                task_kind: TaskKind::TextGeneration,
                priority: TaskPriority::High,
                delivery_mode: GenerationDeliveryMode::Stream,
                batch_policy: None,
                project_id: None,
                root_project_id: None,
                source_snapshot_id: None,
                task_scope: None,
                workflow_run_id: None,
                generation_run_id: None,
                target: None,
                root_task_id: None,
                parent_task_id: None,
                item_key: None,
                retry_of_task_id: None,
            },
        )
        .await
        .unwrap()
        .task;
        let task_id = task.checkpoint.task_id;
        if index == 33 {
            unowned = task_id;
            continue;
        }
        agent::create_execution_for_run_lease(
            db.as_ref(),
            AgentExecutionInput {
                run_id: run.id,
                execution_key: format!("start:{index}"),
                execution_kind: "tool_call".into(),
                status: "prepared".into(),
                tool_name: Some("start_generation".into()),
                effect: Some("write".into()),
                replay_policy: Some("safe".into()),
                arguments_json: Some(json!({})),
                resource_preconditions_json: Some(
                    AgentOwnedTask::Generation {
                        task_id: task_id.clone(),
                        attempt: 1,
                    }
                    .preconditions(),
                ),
            },
            claimed.lease_token.as_deref().unwrap(),
        )
        .await
        .unwrap();
        owned.push(task_id);
    }
    owned.sort();
    let target = owned.last().unwrap();
    assert_eq!(
        app.generation_cancel_candidates("").await.unwrap().len(),
        32
    );
    assert!(
        !app.generation_cancel_candidates("")
            .await
            .unwrap()
            .iter()
            .any(|task| &task.task_id == target)
    );
    let candidate = app
        .generation_cancel_candidate(target, 1)
        .await
        .unwrap()
        .expect("the 33rd owned task must remain accessible to exact cancellation lookup");
    assert!(!candidate.owner_stopped);
    assert_eq!(&candidate.task_id, target);
    assert_eq!(candidate.attempt, 1);
    assert_eq!(candidate.requested_by_user_id, user.id);
    agent::cancel_run_tree(db.as_ref(), run.id, Some("cancel test"))
        .await
        .unwrap();
    assert!(
        app.generation_cancel_candidate(target, 1)
            .await
            .unwrap()
            .unwrap()
            .owner_stopped
    );
    assert!(app.generation_cancel_candidate(target, 2).await.is_err());
    assert!(app.generation_cancel_candidate(target, 0).await.is_err());
    assert!(
        app.generation_cancel_candidate("invalid-task", 1)
            .await
            .is_err()
    );
    assert!(
        app.generation_cancel_candidate(&unowned, 1)
            .await
            .unwrap()
            .is_none()
    );
}
