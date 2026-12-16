use super::*;
use a4n_api_contract::chapter::ChapterDerivedCleanupHostPort;
use a4n_db_models::models::chapter::chapter;
use a4n_domain::project::ChapterDerivedCleanupArtifacts;
use a4n_llm_provider_contract::provider::{ChatMessage, ChatResponse};
use a4n_scene_host_contract::SceneProfileSyncHostPort;
use a4n_test_support::llm::CountingLlmProvider;
use sea_orm::{ActiveModelTrait, Set, TransactionTrait};
use std::{collections::HashMap, sync::Arc};

struct Template(bool);

#[test]
fn invalid_character_feedback_is_rejected_during_model_output_validation() {
    let mut value = json!({"changes":[{
        "material_kind":"character_arc_progress", "target_id":1, "path":"",
        "operation":"replace", "before":null, "after":"开始反思",
        "reason":"本章明确行为", "source_span_ids":["ch5:s1:f1"]
    }]});
    assert!(
        parse_output(value.clone(), &[])
            .unwrap_err()
            .to_string()
            .contains("必须是对象")
    );
    value["changes"][0]["after"] = json!({"stage":"开始反思"});
    assert_eq!(parse_output(value, &[]).unwrap().changes.len(), 1);
}

#[test]
fn missing_character_target_is_rejected_before_saving_a_success_checkpoint() {
    let mut value = json!({"changes":[{
        "material_kind":"character_voice", "target_id":null, "path":"",
        "operation":"add", "before":null, "after":{"word_choice":"简短直接"},
        "reason":"本章明确对话", "source_span_ids":["ch5:s1:f1"]
    }]});
    assert!(
        parse_output(value.clone(), &[])
            .unwrap_err()
            .to_string()
            .contains("target_id")
    );
    value["changes"][0]["target_id"] = json!(7);
    assert_eq!(parse_output(value, &[]).unwrap().changes.len(), 1);
}

#[test]
fn unsupported_world_feedback_is_rejected_during_model_output_validation() {
    use a4n_domain::fact_feedback::{FactAssertion, WorldFactField};
    let value = json!({"changes":[{
        "material_kind":"world_setting", "target_id":null, "path":"/key_locations/-",
        "operation":"add", "before":null, "after":"旧码头已封闭",
        "reason":"本章明确事实", "source_span_ids":["ch3:s1:f1"]
    }]});
    assert!(
        parse_output(value.clone(), &[])
            .unwrap_err()
            .to_string()
            .contains("明确世界事实")
    );
    let mut fact = WorldFact {
        field: WorldFactField::KeyLocations,
        subject: "旧码头".into(),
        statement: "旧码头已经封闭".into(),
        assertion: FactAssertion::Reported,
        source_span_ids: vec!["ch3:s1:f1".into()],
        evidence: vec![],
    };
    assert!(parse_output(value.clone(), std::slice::from_ref(&fact)).is_err());
    fact.assertion = FactAssertion::Observed;
    assert_eq!(parse_output(value, &[fact]).unwrap().changes.len(), 1);
}

#[async_trait]
impl PromptRenderer for Template {
    async fn render_request_definition(
        &self,
        call_key: &str,
        name: &str,
        variables: &std::collections::HashMap<String, serde_json::Value>,
        project_id: Option<i64>,
    ) -> Result<a4n_domain::prompt::PromptDefinition, a4n_error::AppError> {
        Ok(a4n_domain::prompt::PromptDefinition::text(
            self.render_prompt_for_call(call_key, name, variables, project_id)
                .await?,
        ))
    }

    async fn render_prompt(
        &self,
        name: &str,
        _: &HashMap<String, Value>,
        _: Option<i64>,
    ) -> Result<String, AppError> {
        assert_eq!(name, FACT_CONSOLIDATION_PROMPT);
        if self.0 {
            Ok("归纳正文事实".into())
        } else {
            Err(AppError::ConfigError("测试归纳模板不可用".into()))
        }
    }

    async fn render_prompt_for_call(
        &self,
        _: &str,
        name: &str,
        variables: &HashMap<String, Value>,
        project_id: Option<i64>,
    ) -> Result<String, AppError> {
        self.render_prompt(name, variables, project_id).await
    }
}

struct UnusedMaterialIndex;

#[async_trait]
impl ChapterDerivedCleanupHostPort for UnusedMaterialIndex {
    async fn chapter_embedding_available(&self) -> Result<bool, AppError> {
        unreachable!()
    }

    async fn finish_chapter_derived_cleanup(
        &self,
        _: i64,
        _: i64,
        _: i32,
        _: ChapterDerivedCleanupArtifacts,
    ) -> Result<(), AppError> {
        unreachable!()
    }
    async fn sync_chapter_rag_records(&self, _: i64, _: i64, _: i64) -> Result<(), AppError> {
        unreachable!()
    }
}

#[async_trait]
impl ChapterAnalysisHostPort for UnusedMaterialIndex {
    fn scene_profile_sync_host_port(&self) -> &dyn SceneProfileSyncHostPort {
        unreachable!()
    }
    async fn sync_fact_material_rag_records(
        &self,
        _: i64,
        _: i64,
        blueprint: bool,
        characters: bool,
    ) -> Result<(), AppError> {
        assert!(!blueprint && !characters);
        Ok(())
    }
}

#[tokio::test]
async fn preparation_failure_remains_visible_and_resumes_after_repair() {
    let db = Arc::new(a4n_migration::test_support::connect_test_database().await);
    a4n_test_support::database::ensure_test_user(db.as_ref(), 1).await;
    let context = crate::test_support::TestOrchestratorBuilder::new(db.clone())
        .with_llm(Arc::new(CountingLlmProvider::new(ChatResponse {
            message: ChatMessage::assistant(r#"{"changes":[]}"#),
            usage: None,
            finish_reason: Some("stop".into()),
            reasoning_content: None,
        })))
        .build()
        .await;
    let project = a4n_db::project::create_project_record(
        db.as_ref(),
        a4n_db::project::CreateProjectRecordInput {
            user_id: 1,
            title: "归纳准备失败恢复".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let now = chrono::Utc::now().naive_utc();
    let chapter = chapter::ActiveModel {
        project_id: Set(project.id),
        chapter_number: Set(1),
        content: Set("本章明确正文。".into()),
        word_count: Set(7),
        status: Set("draft".into()),
        analysis_data: Set(Some(json!({"world_facts":[]}))),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(db.as_ref())
    .await
    .unwrap();
    let chapter_record =
        a4n_db::chapter_content::chapter_by_id_for_analysis(db.as_ref(), chapter.id)
            .await
            .unwrap();
    let source_run = context
        .begin_or_resume_workflow_run_validated(workflow_input(
            project.id,
            "chapter_feedback_fixture",
            json!({}),
            None,
        ))
        .await
        .unwrap();
    let tx = db.begin().await.unwrap();
    a4n_db::fact_feedback::record_feedback_completion(&tx, &chapter_record, source_run.id)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let error = context
        .consolidate_facts(
            project.id,
            true,
            None,
            &Template(false),
            &UnusedMaterialIndex,
            Default::default(),
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("模板不可用"));
    let failed = context
        .latest_workflow_run_by_business_key(&business_key(project.id, FACT_CONSOLIDATION_KIND))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(failed.status, "failed");
    assert!(failed.can_resume);
    assert!(context.fact_feedback_warnings(project.id).await.unwrap()[0].contains("模板不可用"));
    context
        .consolidate_facts(
            project.id,
            true,
            Some(failed.id),
            &Template(true),
            &UnusedMaterialIndex,
            Default::default(),
        )
        .await
        .unwrap();
    assert_eq!(
        context
            .workflow_run_model_by_id(failed.id)
            .await
            .unwrap()
            .status,
        "completed"
    );
    assert!(
        context
            .fact_feedback_warnings(project.id)
            .await
            .unwrap()
            .is_empty()
    );
}
