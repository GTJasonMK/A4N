use super::*;
use crate::{
    context::generation::reservation::RootGenerationTaskReservationInput,
    generation::{checkpoint::GenerationCheckpointMetadata, stream::LlmGenerationCheckpoint},
};
use a4n_agent_runtime_contract::{
    AgentExecutionSnapshot, AgentModelExecution, AgentTaskAccountingPort, AgentWorkflowNodeInput,
};
use a4n_api_contract::{generation_tasks::GenerationStartRequestMeta, package::PackageId};
use a4n_error::AppError;
use a4n_llm_provider_contract::provider::{
    ChatChunk, LlmProvider, LlmTraceContext, ModelCapabilities, UsageInfo,
};
use a4n_queue::priority::{TaskKind, TaskPriority};
use a4n_service_protocol::{GenerationDeliveryMode, GenerationTargetRef};
use async_trait::async_trait;
use futures::Stream;
use serde_json::json;
use std::{
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

struct Ledger(Mutex<Option<AgentExecutionSnapshot>>);

#[tokio::test]
async fn optimization_sources_require_core_and_settle_legacy_tasks_without_agent_storage() {
    use sea_orm::ConnectionTrait;

    let db = Arc::new(a4n_migration::test_support::connect_test_database().await);
    a4n_db::package::ensure_host_package_states(
        db.as_ref(),
        &["ai-workflow".into(), "agent".into()],
    )
    .await
    .unwrap();
    let user_id = crate::test_support::create_test_user(db.as_ref()).await;
    let project = a4n_db::project::create_project_record(
        db.as_ref(),
        a4n_db::project::CreateProjectRecordInput {
            user_id,
            title: "saved project".into(),
            description: "keep".into(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let context = crate::test_support::TestOrchestratorBuilder::new(db.clone())
        .build()
        .await;
    db.execute_unprepared("DO $$ DECLARE t RECORD; BEGIN FOR t IN SELECT tablename FROM pg_tables WHERE schemaname = 'public' AND starts_with(tablename, 'agent_') LOOP EXECUTE format('DROP TABLE %I CASCADE', t.tablename); END LOOP; END $$;").await.unwrap();

    for kind in [
        "optimization_chat",
        "optimization_analysis",
        "optimization_patch",
    ] {
        for initiator in [None, Some(PackageId::Agent)] {
            let meta = GenerationStartRequestMeta {
                start_request_id: uuid::Uuid::new_v4().to_string(),
                retry_of_task_id: None,
            };
            let start = context
                .generation
                .reserve_root_generation_task(RootGenerationTaskReservationInput {
                    requested_by_user_id: user_id,
                    initiator_package_id: initiator,
                    meta: &meta,
                    business_key_json: json!({"version":1,"kind":kind,"source":initiator}),
                    input_fingerprint_json: json!({"kind":kind,"saved_input":"keep"}),
                    task_kind: TaskKind::LlmCall,
                    priority: TaskPriority::High,
                    delivery_mode: GenerationDeliveryMode::Stream,
                    batch_policy: None,
                    project_id: project.id,
                    task_scope: kind,
                    target: GenerationTargetRef {
                        kind: kind.into(),
                        id: "1".into(),
                        revision: None,
                    },
                })
                .await
                .unwrap();
            let original = a4n_db::generation::load_generation_task_checkpoint(
                db.as_ref(),
                &start.handle.task_id,
            )
            .await
            .unwrap();
            let result = context
                .acquire_optimization_task_execution(&start.handle)
                .await;
            if initiator.is_none() {
                let execution = result
                    .unwrap()
                    .expect("Core task must be admitted without Agent storage");
                execution
                    .fail(crate::generation::generation_public_error(
                        "generation_request_invalid",
                        "optimization_source",
                        "fixture cleanup",
                    ))
                    .await;
            } else {
                let error = match result {
                    Err(error) => error,
                    Ok(_) => panic!("legacy Agent source was admitted"),
                };
                assert!(
                    error.contains("内容优化任务不支持功能包调用来源 agent"),
                    "{error}"
                );
                let saved = a4n_db::generation::load_generation_task_checkpoint(
                    db.as_ref(),
                    &start.handle.task_id,
                )
                .await
                .unwrap();
                assert_eq!(saved.status, "failed");
                assert_eq!(saved.initiator_package_id, Some("agent".into()));
                assert_eq!(
                    saved.input_fingerprint_sha256,
                    original.input_fingerprint_sha256
                );
                assert!(
                    saved
                        .public_snapshot_json
                        .unwrap()
                        .to_string()
                        .contains("optimization_source")
                );
            }
        }
    }
}

#[async_trait]
impl AgentTaskAccountingPort for Ledger {
    async fn record_node(&self, _: AgentWorkflowNodeInput) -> Result<(), AppError> {
        panic!("unexpected node call")
    }
    async fn prepare_model(
        &self,
        input: AgentModelInput,
    ) -> Result<AgentModelPreparation, AppError> {
        assert!(matches!(input.task, AgentModelTask::Generation { .. }));
        assert!(
            input.max_output_tokens.is_none(),
            "restore must not read current model settings"
        );
        let mut ledger = self.0.lock().unwrap();
        let execution = ledger.get_or_insert_with(|| {
            let mut request = ChatRequest::from_snapshot_value(input.request).unwrap();
            request.max_tokens = Some(12);
            request.stream_include_usage = true;
            serde_json::from_value(json!({"id":1,"run_id":2,"execution_key":"model",
                "execution_kind":"model_call","status":"prepared","arguments_json":request.snapshot_value().unwrap()})).unwrap()
        }).clone();
        Ok(AgentModelPreparation::Ready(AgentModelExecution {
            execution,
            requires_usage: true,
        }))
    }
    async fn record_model(&self, input: AgentModelReceipt) -> Result<(), AppError> {
        let mut ledger = self.0.lock().unwrap();
        let execution = ledger.as_mut().unwrap();
        assert_eq!(input.execution_id, execution.id);
        execution.status = if input.error.is_some() {
            "failed"
        } else if input.response.is_some() {
            "succeeded"
        } else {
            "running"
        }
        .into();
        execution.result_json = input.response;
        execution.error_message = input.error;
        Ok(())
    }
}

struct Provider {
    calls: AtomicUsize,
    scenario: &'static str,
}

#[async_trait]
impl LlmProvider for Provider {
    async fn chat_stream(
        &self,
        request: ChatRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = Result<ChatChunk, AppError>> + Send>>, AppError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        assert_eq!(request.max_tokens, Some(12));
        assert!(request.stream_include_usage);
        let chunk = ChatChunk {
            content: Some("雨夜镜头".into()),
            reasoning_content: None,
            tool_calls: None,
            finish_reason: Some("stop".into()),
            index: 0,
            usage: (self.scenario != "missing_usage").then_some(UsageInfo {
                prompt_tokens: 10,
                completion_tokens: 4,
                total_tokens: 14,
                prompt_cache_hit_tokens: None,
                prompt_cache_miss_tokens: None,
                prompt_cache_write_tokens: None,
            }),
        };
        let mut chunks = vec![Ok(chunk)];
        if self.scenario == "failure_after_usage" {
            chunks.push(Err(AppError::LlmError("断流".into())));
        }
        Ok(Box::pin(futures::stream::iter(chunks)))
    }
    fn model_name(&self) -> &str {
        "test"
    }
    fn capabilities(&self) -> ModelCapabilities {
        ModelCapabilities {
            max_context_tokens: 1000,
            max_output_tokens: 12,
        }
    }
}

#[tokio::test]
async fn agent_generation_restores_receipts_without_model_config_and_keeps_failed_usage() {
    for scenario in ["success", "missing_usage", "failure_after_usage"] {
        let db = Arc::new(a4n_migration::test_support::connect_test_database().await);
        a4n_db::package::ensure_host_package_states(
            db.as_ref(),
            &["ai-workflow".into(), "video".into()],
        )
        .await
        .unwrap();
        let user_id = crate::test_support::create_test_user(db.as_ref()).await;
        let project = a4n_db::project::create_project_record(
            db.as_ref(),
            a4n_db::project::CreateProjectRecordInput {
                user_id,
                title: scenario.into(),
                description: String::new(),
                project_type: "novel_long".into(),
            },
        )
        .await
        .unwrap();
        let ledger = Arc::new(Ledger(Mutex::new(None)));
        let provider = Arc::new(Provider {
            calls: AtomicUsize::new(0),
            scenario,
        });
        let context = crate::test_support::TestOrchestratorBuilder::new(db.clone())
            .with_agent_task_accounting(ledger.clone())
            .with_llm(provider.clone())
            .build()
            .await;
        let meta = GenerationStartRequestMeta {
            start_request_id: uuid::Uuid::new_v4().to_string(),
            retry_of_task_id: None,
        };
        let start = context
            .generation
            .reserve_root_generation_task(RootGenerationTaskReservationInput {
                requested_by_user_id: user_id,
                initiator_package_id: Some(PackageId::Agent),
                meta: &meta,
                business_key_json: json!({"version":1,"test":scenario}),
                input_fingerprint_json: json!({"test":scenario}),
                task_kind: TaskKind::LlmCall,
                priority: TaskPriority::High,
                delivery_mode: GenerationDeliveryMode::Stream,
                batch_policy: None,
                project_id: project.id,
                task_scope: "director_segment_prompt",
                target: GenerationTargetRef {
                    kind: "visual_plan_segment".into(),
                    id: "1".into(),
                    revision: None,
                },
            })
            .await
            .unwrap();
        let execution = context
            .acquire_generation_task_execution(&start.handle)
            .await
            .unwrap()
            .unwrap();
        let session = execution.session.clone();
        let mut request = ChatRequest::system_user("rules", "镜头", None, None);
        request.trace_context = Some(LlmTraceContext {
            workflow: "director_segment_prompt".into(),
            step_key: "segment:1".into(),
            call_key: Some("segment:1".into()),
            project_id: None,
            root_project_id: None,
            generation_run_id: None,
            workflow_run_id: None,
            input_fingerprint_sha256: None,
            context_plan_json: None,
            context_pack_refs_json: None,
        });
        let make_input = || LlmGenerationRequest {
            request: request.clone(),
            stream_id: "prompt".into(),
            cancellation: execution.permit.cancellation_token(),
            usage_base: None,
            checkpoint: Some(LlmGenerationCheckpoint {
                writer: &execution.checkpoint_writer,
                session: &session,
                metadata: GenerationCheckpointMetadata::default(),
            }),
        };
        let result = context
            .execute_generation_task_llm(user_id, &execution.publisher, make_input())
            .await;
        assert_eq!(provider.calls.load(Ordering::SeqCst), 1);
        let stored = ledger.0.lock().unwrap().clone().unwrap();
        if scenario == "success" {
            assert_eq!(result.unwrap().content, "雨夜镜头");
            assert_eq!(stored.status, "succeeded");
            context
                .execute_generation_task_llm(user_id, &execution.publisher, make_input())
                .await
                .unwrap();
            assert_eq!(
                provider.calls.load(Ordering::SeqCst),
                1,
                "replay must not dispatch"
            );
            assert_eq!(
                session.snapshot().streams[0].text,
                "雨夜镜头",
                "replay must not append duplicate text"
            );
            ledger.0.lock().unwrap().as_mut().unwrap().status = "running".into();
        } else {
            assert!(result.is_err());
            assert_eq!(stored.status, "failed");
            assert_eq!(
                stored.result_json.unwrap()["usage"].is_null(),
                scenario == "missing_usage"
            );
        }
        assert!(
            context
                .execute_generation_task_llm(user_id, &execution.publisher, make_input())
                .await
                .is_err()
        );
        assert_eq!(
            provider.calls.load(Ordering::SeqCst),
            1,
            "uncertain or failed outcome must not dispatch"
        );
        execution
            .fail(generation_public_error(
                "generation_request_invalid",
                "test",
                "test cleanup",
            ))
            .await;
    }
}
