use super::*;
use a4n_api_contract::{
    agent::{AgentExecutionMode, EnsureMainAgentThreadInput, SendAgentMessageInput},
    chapter_visual_plan::StartVisualPlanPromptGenerationInput,
    generation_tasks::GenerationStartRequestMeta,
    image_generation::{ImageGenerationOperation, StartImageGenerationInput},
};
use a4n_db::{
    agent,
    generation::{ReserveGenerationTaskInput, reserve_generation_task},
};
use a4n_domain::agent::{AgentExecutionInput, AgentWorkflowOrigin};
use a4n_queue::priority::{TaskKind, TaskPriority};
use a4n_service_protocol::GenerationDeliveryMode;
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

async fn fixture(
    image: bool,
    mode: AgentExecutionMode,
    approve: bool,
) -> (
    Arc<sea_orm::DatabaseConnection>,
    AgentApplication,
    AgentGenerationBindInput,
    ReserveGenerationTaskInput,
) {
    let db = Arc::new(a4n_migration::test_support::connect_test_database().await);
    a4n_db::package::ensure_host_package_states(
        db.as_ref(),
        &[
            "ai-workflow".into(),
            "image-generation".into(),
            "agent".into(),
        ],
    )
    .await
    .unwrap();
    let user = a4n_db::auth::create_user_summary(
        db.as_ref(),
        "bind",
        "bind@example.invalid",
        "test",
        "user",
    )
    .await
    .unwrap();
    let project = a4n_db::project::create_project_record(
        db.as_ref(),
        a4n_db::project::CreateProjectRecordInput {
            user_id: user.id,
            title: "bind".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let app = AgentApplication::new(a4n_db::DbHandle::new(db.clone()));
    let thread = app
        .ensure_main_thread(user.id, EnsureMainAgentThreadInput { title: None })
        .await
        .unwrap();
    app.send_message(
        user.id,
        SendAgentMessageInput {
            thread_id: thread.id,
            client_message_id: Uuid::new_v4().to_string(),
            content: "生成任务".into(),
            execution_mode: mode,
            ..Default::default()
        },
        false,
        false,
    )
    .await
    .unwrap();
    let claimed = agent::claim_runnable_run(db.as_ref(), "binding-worker")
        .await
        .unwrap()
        .unwrap();
    let meta = GenerationStartRequestMeta {
        start_request_id: Uuid::new_v4().to_string(),
        retry_of_task_id: None,
    };
    let (arguments, fingerprint, tool, kind) = if image {
        let input = StartImageGenerationInput {
            meta: meta.clone(),
            project_id: project.id,
            operation: ImageGenerationOperation::Scene {
                prompt: "雨夜".into(),
                config_id: None,
                chapter_id: None,
                width: 512,
                height: 512,
            },
        };
        (
            serde_json::to_value(&input).unwrap(),
            input.input_fingerprint_json(),
            "start_image_generation",
            TaskKind::ImageGeneration,
        )
    } else {
        let input = StartVisualPlanPromptGenerationInput {
            meta: meta.clone(),
            project_id: project.id,
            source_chapter_id: 11,
            record_id: 7,
            expected_revision: 1,
            segment_id: "segment".into(),
            user_description: "雨夜".into(),
        };
        (
            serde_json::to_value(&input).unwrap(),
            input.input_fingerprint_json(),
            "start_visual_plan_prompt_generation",
            TaskKind::LlmCall,
        )
    };
    let mut lease = claimed.lease_token.clone().unwrap();
    let operation = json!({"tool":tool,"arguments":{"input":arguments.clone()}});
    let execution = agent::create_execution_for_run_lease(
        db.as_ref(),
        AgentExecutionInput {
            run_id: claimed.id,
            execution_key: "start".into(),
            execution_kind: "tool_call".into(),
            status: "prepared".into(),
            tool_name: Some(tool.into()),
            effect: Some("write".into()),
            replay_policy: Some("reconcile_required".into()),
            arguments_json: Some(json!({"input":arguments})),
            resource_preconditions_json: None,
        },
        &lease,
    )
    .await
    .unwrap();
    if approve {
        let (grant, _, _) = agent::request_approval_for_run_lease(
            db.as_ref(),
            &lease,
            a4n_domain::agent::AgentApprovalInput {
                thread_id: claimed.thread_id,
                run_id: claimed.id,
                execution_id: execution.id,
                operation_digest: a4n_domain::generation::canonical_json_sha256(&operation)
                    .unwrap(),
                operation_json: operation,
                resource_preconditions_json: None,
                expires_at: None,
            },
        )
        .await
        .unwrap();
        agent::resolve_approval_for_run(db.as_ref(), grant.id, user.id, true, None)
            .await
            .unwrap();
        lease = agent::claim_runnable_run(db.as_ref(), "binding-worker")
            .await
            .unwrap()
            .unwrap()
            .lease_token
            .unwrap();
    }
    for status in ["dispatching", "running"] {
        agent::update_execution_for_run_lease(
            db.as_ref(),
            claimed.id,
            &lease,
            execution.id,
            status,
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap();
    }
    let input = ReserveGenerationTaskInput {
        requested_by_user_id: user.id,
        initiator_package_id: Some("agent".into()),
        start_request_id: meta.start_request_id,
        business_key_json: json!({"version":1,"binding":image}),
        input_fingerprint_json: fingerprint,
        task_kind: kind,
        priority: TaskPriority::High,
        delivery_mode: GenerationDeliveryMode::Stream,
        batch_policy: None,
        project_id: Some(project.id),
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
    };
    let task = reserve_generation_task(db.as_ref(), input.clone())
        .await
        .unwrap()
        .task;
    let binding = AgentGenerationBindInput {
        origin: AgentWorkflowOrigin {
            run_id: claimed.id,
            execution_id: execution.id,
            lease_token: lease,
        },
        task_id: task.checkpoint.task_id,
        attempt: task.checkpoint.attempt as u32,
    };
    (db, app, binding, input)
}

#[tokio::test]
async fn generation_binding_is_fenced_to_approved_input_source_and_attempt_and_is_idempotent() {
    for image in [false, true] {
        let (db, app, binding, input) = fixture(image, AgentExecutionMode::Autonomous, false).await;
        let mut stale = binding.clone();
        stale.origin.lease_token = "stale".into();
        assert!(app.bind_owned_generation(stale).await.is_err());
        let mut wrong_attempt = binding.clone();
        wrong_attempt.attempt += 1;
        assert!(app.bind_owned_generation(wrong_attempt).await.is_err());
        for ordinary in [false, true] {
            let mut other = input.clone();
            other.start_request_id = Uuid::new_v4().to_string();
            other.business_key_json = json!({"version":1,"other":ordinary});
            if ordinary {
                other.initiator_package_id = None;
            } else {
                other.input_fingerprint_json = json!({"unapproved":true});
            }
            let task = reserve_generation_task(db.as_ref(), other)
                .await
                .unwrap()
                .task;
            let mut mismatch = binding.clone();
            mismatch.task_id = task.checkpoint.task_id;
            assert!(app.bind_owned_generation(mismatch.clone()).await.is_err());
            assert!(
                agent::generation_owner(db.as_ref(), &mismatch.task_id, mismatch.attempt)
                    .await
                    .unwrap()
                    .is_none()
            );
        }
        assert!(
            agent::generation_owner(db.as_ref(), &binding.task_id, binding.attempt)
                .await
                .unwrap()
                .is_none()
        );
        app.bind_owned_generation(binding.clone()).await.unwrap();
        app.bind_owned_generation(binding.clone()).await.unwrap();
        assert_eq!(
            agent::generation_owner(db.as_ref(), &binding.task_id, binding.attempt)
                .await
                .unwrap()
                .unwrap()
                .id,
            binding.origin.run_id
        );
        {
            use a4n_db_models::models::agent::run;
            use sea_orm::{ActiveModelTrait, EntityTrait, Set};
            let row = run::Entity::find_by_id(binding.origin.run_id)
                .one(db.as_ref())
                .await
                .unwrap()
                .unwrap();
            let mut row: run::ActiveModel = row.into();
            row.budget_json = Set(json!({"max_duration_seconds":1}));
            row.started_at = Set(Some(
                (chrono::Utc::now() - chrono::Duration::seconds(10)).naive_utc(),
            ));
            row.update(db.as_ref()).await.unwrap();
            assert!(app.bind_owned_generation(binding.clone()).await.is_err());
        }
        agent::cancel_run_tree(db.as_ref(), binding.origin.run_id, Some("cancel"))
            .await
            .unwrap();
        assert!(app.bind_owned_generation(binding).await.is_err());
    }
}

#[tokio::test]
async fn generation_binding_requires_review_approval_and_does_not_revive_a_stopped_task() {
    use a4n_db_models::models::generation::generation_task_checkpoint;
    use sea_orm::{ActiveModelTrait, EntityTrait, Set};
    let (db, app, binding, _) = fixture(false, AgentExecutionMode::ReviewWrites, false).await;
    assert!(app.bind_owned_generation(binding.clone()).await.is_err());
    let (db2, app2, binding2, _) = fixture(true, AgentExecutionMode::Autonomous, false).await;
    let task = generation_task_checkpoint::Entity::find_by_id(&binding2.task_id)
        .one(db2.as_ref())
        .await
        .unwrap()
        .unwrap();
    let mut task: generation_task_checkpoint::ActiveModel = task.into();
    task.status = Set("interrupted".into());
    task.completed_at = Set(Some(chrono::Utc::now().naive_utc()));
    task.update(db2.as_ref()).await.unwrap();
    assert!(app2.bind_owned_generation(binding2.clone()).await.is_err());
    assert!(
        agent::generation_owner(db2.as_ref(), &binding2.task_id, binding2.attempt)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        agent::generation_owner(db.as_ref(), &binding.task_id, binding.attempt)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn generation_binding_accepts_reviewed_starts_after_a_new_claim() {
    for image in [false, true] {
        let (db, app, binding, _) = fixture(image, AgentExecutionMode::ReviewWrites, true).await;
        app.bind_owned_generation(binding.clone()).await.unwrap();
        assert_eq!(
            agent::generation_owner(db.as_ref(), &binding.task_id, binding.attempt)
                .await
                .unwrap()
                .unwrap()
                .id,
            binding.origin.run_id
        );
    }
}

#[tokio::test]
async fn generation_model_shares_budget_fences_attempt_and_preserves_late_receipts() {
    use a4n_agent_runtime_contract::{
        AgentModelInput, AgentModelPreparation, AgentModelReceipt, AgentModelTask,
        AgentTaskAccountingPort,
    };
    use a4n_db_models::models::{agent::run, generation::generation_task_checkpoint};
    use a4n_llm_provider_contract::provider::{
        ChatMessage, ChatRequest, ChatResponse, LlmTraceContext, UsageInfo,
    };
    use sea_orm::{ActiveModelTrait, Set};

    let (db, app, binding, _) = fixture(false, AgentExecutionMode::Autonomous, false).await;
    let task = AgentModelTask::Generation {
        task_id: binding.task_id.clone(),
        attempt: binding.attempt,
    };
    let mut request = ChatRequest::system_user("rules", "镜头", None, None);
    request.trace_context = Some(LlmTraceContext {
        input_fingerprint_sha256: Some("original".into()),
        project_id: None,
        root_project_id: None,
        workflow: "director_segment_prompt".into(),
        step_key: "segment:1".into(),
        generation_run_id: None,
        workflow_run_id: None,
        call_key: Some("segment:1".into()),
        context_plan_json: None,
        context_pack_refs_json: None,
    });
    let mut input = AgentModelInput {
        task: task.clone(),
        call_key: "segment:1".into(),
        request: request.snapshot_value().unwrap(),
        max_output_tokens: None,
    };
    assert!(
        app.prepare_model(input.clone()).await.is_err(),
        "unbound source must fail"
    );
    app.bind_owned_generation(binding.clone()).await.unwrap();
    generation_task_checkpoint::ActiveModel {
        task_id: Set(binding.task_id.clone()),
        status: Set("running".into()),
        ..Default::default()
    }
    .update(db.as_ref())
    .await
    .unwrap();
    run::ActiveModel {
        id: Set(binding.origin.run_id),
        budget_json: Set(json!({"max_model_calls":1,"max_tokens":5000})),
        ..Default::default()
    }
    .update(db.as_ref())
    .await
    .unwrap();
    let mut wrong = input.clone();
    wrong.task = AgentModelTask::Generation {
        task_id: binding.task_id.clone(),
        attempt: binding.attempt + 1,
    };
    assert!(app.prepare_model(wrong).await.is_err());
    assert!(matches!(
        app.prepare_model(input.clone()).await.unwrap(),
        AgentModelPreparation::OutputLimitRequired
    ));
    input.max_output_tokens = Some(100);
    let AgentModelPreparation::Ready(prepared) = app.prepare_model(input.clone()).await.unwrap()
    else {
        panic!("model reservation required")
    };
    assert!(prepared.requires_usage);
    let persisted =
        ChatRequest::from_snapshot_value(prepared.execution.arguments_json.clone().unwrap())
            .unwrap();
    assert_eq!(persisted.max_tokens, Some(100));
    assert!(persisted.stream_include_usage);
    input.max_output_tokens = None;
    let AgentModelPreparation::Ready(duplicate) = app.prepare_model(input.clone()).await.unwrap()
    else {
        panic!("persisted request required")
    };
    assert_eq!(duplicate.execution.id, prepared.execution.id);
    let mut wrong = input.clone();
    wrong.request["trace_context"]["input_fingerprint_sha256"] = json!("changed");
    assert!(app.prepare_model(wrong).await.is_err());
    let mut receipt = AgentModelReceipt {
        task,
        execution_id: prepared.execution.id,
        response: None,
        error: None,
    };
    app.record_model(receipt.clone()).await.unwrap();
    let mut next = input.clone();
    next.call_key = "segment:2".into();
    next.request["trace_context"]["call_key"] = json!("segment:2");
    next.max_output_tokens = Some(100);
    assert!(
        app.prepare_model(next).await.is_err(),
        "one budget cannot admit a second model call"
    );
    agent::cancel_run_tree(db.as_ref(), binding.origin.run_id, Some("cancel"))
        .await
        .unwrap();
    let response = ChatResponse {
        message: ChatMessage::assistant("镜头"),
        usage: Some(UsageInfo {
            prompt_tokens: 10,
            completion_tokens: 4,
            total_tokens: 14,
            prompt_cache_hit_tokens: None,
            prompt_cache_miss_tokens: None,
            prompt_cache_write_tokens: None,
        }),
        finish_reason: Some("stop".into()),
        reasoning_content: None,
    };
    receipt.response = Some(serde_json::to_value(response).unwrap());
    app.record_model(receipt.clone()).await.unwrap();
    app.record_model(receipt.clone()).await.unwrap();
    receipt.response.as_mut().unwrap()["usage"]["total_tokens"] = json!(15);
    assert!(app.record_model(receipt).await.is_err());
    assert_eq!(
        app.run_budget_snapshot(binding.origin.run_id)
            .await
            .unwrap()
            .remaining
            .max_tokens,
        Some(4986)
    );
}
