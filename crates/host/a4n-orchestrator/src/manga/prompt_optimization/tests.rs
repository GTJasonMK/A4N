use std::collections::HashMap;

use a4n_api_contract::manga::{
    MangaPromptOptimizationDraft, manga_prompt_optimization_output_schema,
};
use a4n_error::AppError;
use a4n_prompt::rendering::PromptRenderer;
use async_trait::async_trait;
use serde_json::{Value, json};

use super::{
    manga_prompt_optimization_llm_error, request::build_manga_prompt_optimization_request,
};

struct TestPromptRenderer;

#[async_trait]
impl PromptRenderer for TestPromptRenderer {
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
        template_name: &str,
        variables: &HashMap<String, Value>,
        _project_id: Option<i64>,
    ) -> Result<String, AppError> {
        Ok(match template_name {
            "manga_prompt_optimization" => "system prompt".to_string(),
            "manga_prompt_optimization_user" => variables
                .get("payload")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            other => panic!("unexpected prompt: {other}"),
        })
    }

    async fn render_prompt_for_call(
        &self,
        _: &str,
        template_name: &str,
        variables: &HashMap<String, Value>,
        project_id: Option<i64>,
    ) -> Result<String, AppError> {
        self.render_prompt(template_name, variables, project_id)
            .await
    }
}

#[test]
fn prompt_optimization_llm_error_preserves_cancelled() {
    assert!(matches!(
        manga_prompt_optimization_llm_error(AppError::Cancelled),
        AppError::Cancelled
    ));
}

#[tokio::test]
async fn request_sends_one_payload_without_context_manifest() {
    let payload = json!({
        "current_prompt": {"image_prompt": "旧提示词", "dialogue_text": "你好"},
        "instruction": "增强构图",
    });
    let draft = MangaPromptOptimizationDraft {
        project_id: 33,
        chapter_id: 22,
        prompt_id: 11,
        payload: serde_json::to_string_pretty(&payload).unwrap(),
    };
    let request = build_manga_prompt_optimization_request(&TestPromptRenderer, &draft)
        .await
        .expect("request should build");
    let format = request.response_format.as_ref().unwrap();
    assert_eq!(format.r#type, "json_schema");
    assert_eq!(
        format.json_schema.as_ref().unwrap().schema,
        manga_prompt_optimization_output_schema()
    );
    assert!(
        request
            .messages
            .iter()
            .any(|message| message.content.contains("[A4N_OUTPUT_CONTRACT]"))
    );
    assert!(request.context_manifest_json.is_none());
    let payload: Value =
        serde_json::from_str(&request.messages[1].content).expect("payload should be JSON");
    assert_eq!(payload["current_prompt"]["image_prompt"], "旧提示词");
    assert_eq!(payload["current_prompt"]["dialogue_text"], "你好");
    assert_eq!(payload["instruction"], "增强构图");
    let trace = request
        .trace_context
        .as_ref()
        .expect("trace context should exist");
    assert_eq!(trace.workflow, "manga_prompt_optimization");
    assert_eq!(
        trace.call_key.as_deref(),
        Some("optimize_manga_prompt:prompt:11")
    );
    assert_eq!(
        trace.input_fingerprint_sha256.as_deref().map(str::len),
        Some(64)
    );
}
