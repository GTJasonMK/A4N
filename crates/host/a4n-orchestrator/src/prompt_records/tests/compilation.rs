use std::{collections::HashMap, sync::Arc, time::Duration};

use a4n_api_contract::prompt::PromptExecutionContext;
use a4n_domain::prompt::PromptDefinition;
use sea_orm::{ConnectOptions, Database};

use super::super::PROJECT_CONTEXT_ROOT;

#[tokio::test]
async fn trial_keeps_the_raw_response_and_reports_an_invalid_downstream_projection() {
    use a4n_api_contract::prompt::{
        PreviewPromptInput, PromptMutationApplicationPort, RunPromptTrialInput,
    };
    let db = a4n_migration::test_support::connect_test_database().await;
    a4n_test_support::database::ensure_test_user(&db, 1).await;
    let response = r#"{"result":{"ai_message":"原始结果"},"note":"保留注释"}"#;
    let context = crate::test_support::TestOrchestratorBuilder::new(Arc::new(db))
        .with_llm(Arc::new(a4n_test_support::llm::SequenceLlmProvider::new(
            vec![response],
        )))
        .build()
        .await;
    let mut definition = PromptDefinition::text("输出结果与注释".into());
    definition.output_contract = Some(serde_json::from_value(serde_json::json!({
        "schema":{"type":"object","required":["result","note"],"properties":{"result":{"type":"object"},"note":{"type":"string"}}},
        "projection":{"kind":"path","path":"/note"}
    })).unwrap());
    let result = context
        .run_trial(
            &PromptExecutionContext::new(Some(1), None),
            1,
            RunPromptTrialInput {
                trial_id: uuid::Uuid::new_v4().to_string(),
                preview: PreviewPromptInput {
                    name: "inspiration".into(),
                    definition,
                    variables: HashMap::new(),
                    input: "继续构思".into(),
                    project_id: None,
                    output_name: None,
                },
            },
        )
        .await
        .unwrap();
    assert!(result.error.is_none(), "{:?}", result.error);
    assert_eq!(result.response.as_deref(), Some(response));
    assert!(
        result.validation_error.is_some(),
        "schema-valid text mapped to a business object must be rejected"
    );
}

#[tokio::test]
async fn array_output_preview_uses_the_executable_contract_instead_of_json_object_mode() {
    let db = a4n_migration::test_support::connect_test_database().await;
    let context = crate::test_support::TestOrchestratorBuilder::new(Arc::new(db))
        .build()
        .await;
    let (preview, request) = context
        .build_prompt_preview(
            &PromptExecutionContext::new(None, None),
            a4n_api_contract::prompt::PreviewPromptInput {
                name: "character_conflict_check".into(),
                definition: PromptDefinition::text("检查资料中的角色冲突".into()),
                variables: HashMap::new(),
                input: "资料中没有冲突".into(),
                project_id: None,
                output_name: None,
            },
        )
        .await
        .unwrap();
    let request = request.unwrap();
    assert!(request.response_format.is_none());
    assert!(
        request
            .output_validator()
            .unwrap()
            .unwrap()
            .validate(&serde_json::json!([]))
            .is_ok()
    );
    assert!(
        preview.request["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|message| {
                message["content"].as_str().is_some_and(|content| {
                    content.contains("[A4N_OUTPUT_CONTRACT]")
                        && content.contains("\"type\":\"array\"")
                })
            })
    );
}

#[tokio::test]
async fn text_and_agent_previews_keep_their_actual_protocols_and_reject_wrong_output_contracts() {
    let db = a4n_migration::test_support::connect_test_database().await;
    let context = crate::test_support::TestOrchestratorBuilder::new(Arc::new(db))
        .build()
        .await;
    let execution = PromptExecutionContext::new(None, None);
    let sample =
        |name: &str, definition, output_name| a4n_api_contract::prompt::PreviewPromptInput {
            name: name.into(),
            definition,
            variables: HashMap::new(),
            input: "当前任务".into(),
            project_id: None,
            output_name,
        };
    let text = PromptDefinition::text("只返回正文".into());
    let (preview, request) = context
        .build_prompt_preview(
            &execution,
            sample("canvas_text_transform", text.clone(), None),
        )
        .await
        .unwrap();
    assert!(preview.request.get("response_format").is_none());
    assert!(request.unwrap().output_validator().unwrap().is_none());
    let mut wrong_text = text.clone();
    wrong_text.output_contract = Some(
        serde_json::from_value(serde_json::json!({
            "schema":{"type":"object"}, "projection":{"kind":"path","path":""},
        }))
        .unwrap(),
    );
    assert!(
        context
            .build_prompt_preview(
                &execution,
                sample("canvas_text_transform", wrong_text, None)
            )
            .await
            .unwrap_err()
            .to_string()
            .contains("不能配置")
    );
    let mut agent = text;
    agent.messages.retain(|message| {
        !matches!(
            message.source,
            a4n_domain::prompt::PromptMessageSource::Input
        )
    });
    agent
        .messages
        .push(a4n_domain::prompt::PromptMessageDefinition {
            id: "history".into(),
            role: None,
            source: a4n_domain::prompt::PromptMessageSource::History,
        });
    assert!(
        context
            .build_prompt_preview(&execution, sample("agent_method", agent.clone(), None))
            .await
            .unwrap_err()
            .to_string()
            .contains("请选择")
    );
    assert!(
        context
            .build_prompt_preview(
                &execution,
                sample("agent_method", agent.clone(), Some("native_tools".into()))
            )
            .await
            .unwrap_err()
            .to_string()
            .contains("工具与权限")
    );
    let (_, request) = context
        .build_prompt_preview(
            &execution,
            sample("agent_method", agent, Some("agent_json_compat".into())),
        )
        .await
        .unwrap();
    let request = request.unwrap();
    assert!(
        request
            .messages
            .iter()
            .any(|message| message.content == "当前任务")
    );
    assert_eq!(request.response_format.unwrap().r#type, "json_object");
}

#[tokio::test]
async fn project_context_compilation_does_not_reserve_a_second_database_connection() {
    let (database, url) = a4n_migration::test_support::connect_test_database_with_url().await;
    a4n_test_support::database::ensure_test_user(&database, 1).await;
    let project = a4n_db::project::create_project_record(
        &database,
        a4n_db::project::CreateProjectRecordInput {
            user_id: 1,
            title: "单连接项目资料".into(),
            description: String::new(),
            project_type: "novel_long".into(),
        },
    )
    .await
    .unwrap();
    let mut options = ConnectOptions::new(url);
    options.max_connections(1).min_connections(1);
    let connection = Database::connect(options).await.unwrap();
    let context = crate::test_support::TestOrchestratorBuilder::new(Arc::new(connection))
        .build()
        .await;
    let execution = PromptExecutionContext::new(None, None);
    let definition = PromptDefinition::text(format!("{{{{ {PROJECT_CONTEXT_ROOT}.title }}}}"));
    let compiled = tokio::time::timeout(
        Duration::from_secs(3),
        context.compile_prompt_definition(
            &execution,
            "prompt:canvas_text_transform",
            "canvas_text_transform",
            Some(definition.clone()),
            &HashMap::new(),
            Some(project.id),
            false,
        ),
    )
    .await
    .expect("request compilation must finish with one database connection")
    .unwrap();
    assert_eq!(compiled.regions[0].content, project.title);
    let mut definition = definition;
    definition
        .bindings
        .push(a4n_domain::content::ContentFieldBinding {
            variable: PROJECT_CONTEXT_ROOT.into(),
            producer: "writing".into(),
            field_id: None,
            required: true,
            document_id: None,
            chapter_id: None,
        });
    for sample_bindings in [false, true] {
        let result = context
            .compile_prompt_definition(
                &execution,
                "prompt:canvas_text_transform",
                "canvas_text_transform",
                Some(definition.clone()),
                &HashMap::new(),
                Some(project.id),
                sample_bindings,
            )
            .await;
        if sample_bindings {
            assert_eq!(result.unwrap().regions[0].content, project.title);
        } else {
            assert!(result.unwrap_err().to_string().contains("重名"));
        }
    }
}
