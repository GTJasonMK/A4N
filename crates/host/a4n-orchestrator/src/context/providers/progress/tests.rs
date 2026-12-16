use super::*;
use crate::workflow::WorkflowProgressEventInput;
use a4n_api_contract::{
    blueprint::StartBlueprintGenerationInput, generation_tasks::GenerationStartRequestMeta,
};
use a4n_db_models::models::generation::workflow_run;
use a4n_llm_provider_contract::provider::{ChatMessage, ChatResponse, LlmTraceContext};
use a4n_progress::ProgressPhaseKind;
use sea_orm::{ActiveModelTrait, Set};
use serde_json::Value;

#[tokio::test]
async fn structured_progress_cancellation_remains_a_typed_cancellation() {
    let db = Arc::new(a4n_migration::test_support::connect_test_database().await);
    let service = crate::test_support::TestOrchestratorBuilder::new(db)
        .build()
        .await;
    let error = service
        .chat_json_stream_result_with_sink(
            crate::structured_llm::ChatJsonStreamInput {
                request: ChatRequest::system_user("JSON", "task", None, Some(100)),
                prompt_name: "cancel-test",
                truncated_message: "truncated",
                structured_progress: None,
                cancel_token: None,
            },
            |_, _| Err(AppError::Cancelled),
            None,
        )
        .await
        .unwrap_err();
    assert!(matches!(error, AppError::Cancelled));
}

#[tokio::test]
async fn model_phase_keeps_business_counters_advanced_after_the_call_started() {
    let db = Arc::new(a4n_migration::test_support::connect_test_database().await);
    let service = crate::test_support::TestOrchestratorBuilder::new(db.clone())
        .build()
        .await;
    let now = chrono::Utc::now().naive_utc();
    let run = workflow_run::ActiveModel {
        business_key: Set(uuid::Uuid::new_v4().to_string()),
        workflow_kind: Set("progress_test".into()),
        status: Set("running".into()),
        can_resume: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(db.as_ref())
    .await
    .unwrap();
    let mut request = ChatRequest::system_user("JSON", "task", None, Some(100));
    request.trace_context = Some(LlmTraceContext {
        workflow: "progress_test".into(),
        step_key: "plan".into(),
        workflow_run_id: Some(run.id),
        project_id: None,
        root_project_id: None,
        generation_run_id: None,
        call_key: Some("plan".into()),
        input_fingerprint_sha256: None,
        context_plan_json: None,
        context_pack_refs_json: None,
    });
    let publisher = ModelProgressPublisher::new(&service, &request, None, false)
        .await
        .unwrap();
    service
        .record_workflow_progress_event(WorkflowProgressEventInput {
            workflow_run_id: run.id,
            task_id: None,
            current: 63,
            total: 100,
            message: "已完成业务条目",
            meta: None,
        })
        .await
        .unwrap();
    publisher
        .progress(crate::generation::generation_progress(
            "provider_wait",
            ProgressPhaseKind::ModelWait,
            "等待模型输出",
        ))
        .await
        .unwrap();
    let progress = service
        .workflow_run_summary(run.id)
        .await
        .unwrap()
        .progress
        .unwrap();
    assert_eq!((progress.current, progress.total), (63, 100));
    workflow_run::ActiveModel {
        id: Set(run.id),
        active_task_id: Set(Some("replacement-task".into())),
        ..Default::default()
    }
    .update(db.as_ref())
    .await
    .unwrap();
    let error = publisher
        .progress(crate::generation::generation_progress(
            "provider_wait",
            ProgressPhaseKind::ModelWait,
            "迟到的旧任务进度",
        ))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("workflow_task_changed"));
}

#[tokio::test]
async fn correction_automatically_reaches_the_bound_generation_session() {
    let db = Arc::new(a4n_migration::test_support::connect_test_database().await);
    a4n_test_support::database::ensure_test_user(&db, 1).await;
    a4n_db::package::ensure_host_package_states(db.as_ref(), &["ai-workflow".into()])
        .await
        .unwrap();
    let service = crate::test_support::TestOrchestratorBuilder::new(db.clone())
        .with_llm(Arc::new(a4n_test_support::llm::SequenceLlmProvider::new(
            vec![r#"{"id":1}"#],
        )))
        .build()
        .await;
    let now = chrono::Utc::now().naive_utc();
    let project = a4n_db::project::create_project_record(
        db.as_ref(),
        a4n_db::project::CreateProjectRecordInput {
            user_id: 1,
            title: "progress test".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let start = service
        .start_blueprint_generation_task(
            1,
            &StartBlueprintGenerationInput {
                meta: GenerationStartRequestMeta {
                    start_request_id: uuid::Uuid::new_v4().to_string(),
                    retry_of_task_id: None,
                },
                project_id: project.id,
                title: "progress test".into(),
                genre: "test".into(),
                variables: None,
            },
        )
        .await
        .unwrap();
    let execution = service
        .acquire_generation_task_execution(&start.handle)
        .await
        .unwrap()
        .unwrap();
    let run = workflow_run::ActiveModel {
        business_key: Set(uuid::Uuid::new_v4().to_string()),
        workflow_kind: Set("progress_test".into()),
        project_id: Set(Some(project.id)),
        status: Set("running".into()),
        can_resume: Set(true),
        active_task_id: Set(Some(start.handle.task_id.clone())),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(db.as_ref())
    .await
    .unwrap();
    execution
        .publisher
        .progress(ProgressEvent {
            current: Some(81),
            total: Some(100),
            ..crate::generation::generation_progress(
                "plan",
                ProgressPhaseKind::StructuredOutput,
                "正在规划",
            )
        })
        .await
        .unwrap();
    let request = ChatRequest::system_user("JSON integer", "task", None, Some(100))
        .with_trace_context(LlmTraceContext {
            workflow: "progress_test".into(),
            step_key: "plan".into(),
            workflow_run_id: Some(run.id),
            project_id: Some(project.id),
            root_project_id: Some(project.id),
            generation_run_id: None,
            call_key: Some("plan".into()),
            input_fingerprint_sha256: None,
            context_plan_json: None,
            context_pack_refs_json: None,
        });
    let initial = ChatResponse {
        message: ChatMessage::assistant("{}"),
        usage: None,
        finish_reason: Some("stop".into()),
        reasoning_content: None,
    };
    let (_, id) = service
        .validate_llm_response(&request, initial, "test", None, |raw| {
            serde_json::from_str::<Value>(raw)?["id"]
                .as_i64()
                .ok_or_else(|| AppError::LlmError("id required".into()))
        })
        .await
        .unwrap();
    assert_eq!(id, 1);
    let snapshot = execution.session.snapshot();
    let progress = snapshot.progress.unwrap();
    assert_eq!(progress.stage_code, "model_output_correction");
    assert_eq!((progress.current, progress.total), (Some(81), Some(100)));
    assert!(
        snapshot
            .streams
            .iter()
            .any(|stream| stream.stream_id.starts_with("correction_")
                && stream.text == r#"{"id":1}"#)
    );
}
