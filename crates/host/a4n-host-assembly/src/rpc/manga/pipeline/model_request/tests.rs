use a4n_domain::prompt::PromptDefinition;
use a4n_llm_context::{
    COMPRESSION_FOCUSED_RAW, CONTEXT_MANIFEST_SCHEMA_VERSION, LlmContextManifest,
    LlmContextManifestPack, LlmContextManifestPackVariant, preview_context_aware_chat_request,
};

use super::*;

struct TestRenderer;

#[async_trait::async_trait]
impl PromptRenderPort for TestRenderer {
    async fn render_prompt(
        &self,
        _: &str,
        _: &HashMap<String, Value>,
        _: Option<i64>,
    ) -> Result<String, AppError> {
        unreachable!("the host requests a prompt definition");
    }

    async fn render_prompt_for_call(
        &self,
        _: &str,
        _: &str,
        _: &HashMap<String, Value>,
        _: Option<i64>,
    ) -> Result<String, AppError> {
        unreachable!("the host requests a prompt definition");
    }

    async fn render_request_definition(
        &self,
        key: &str,
        name: &str,
        variables: &HashMap<String, Value>,
        project: Option<i64>,
    ) -> Result<PromptDefinition, AppError> {
        assert_eq!(key, "OrchestratorContext.run_manga_preprocessing");
        assert_eq!(name, "manga_preprocessing_facts");
        assert_eq!(project, Some(7));
        assert!(variables.is_empty());
        Ok(PromptDefinition::text("system prompt".into()))
    }
}

#[tokio::test]
async fn manga_llm_request_sends_dynamic_payload_once() {
    let marker = "unique-manga-payload-marker";
    let mut call = prepare_manga_llm_call(
        &TestRenderer,
        7,
        MangaPreviewCallRequest {
            prompt_name: "manga_preprocessing_facts".into(),
            workflow_run_id: Some(42),
            call_key: "manga_pipeline:9:manga_preprocessing_facts:v1".into(),
            call_order: 1,
            user_content: LlmContextManifest {
                schema_version: CONTEXT_MANIFEST_SCHEMA_VERSION,
                packs: vec![LlmContextManifestPack {
                    scope_kind: "chapter".into(),
                    pack_kind: "reference".into(),
                    source_refs_json: None,
                    config_hash: "fixture".into(),
                    required: true,
                    stable_prefix: true,
                    variants: vec![LlmContextManifestPackVariant {
                        compression_level: COMPRESSION_FOCUSED_RAW.into(),
                        canonical_content_json: json!({"language": "zh_cn"}),
                    }],
                }],
                dynamic_user_content: marker.into(),
                output_contract: Some("json".into()),
            },
            temperature: 0.3,
        },
    )
    .await
    .unwrap();

    let trace = call.request.trace_context.as_ref().unwrap();
    assert_eq!(trace.workflow_run_id, Some(42));
    assert_eq!(trace.call_key.as_deref(), Some(call.call_key.as_str()));
    assert_eq!(
        trace.input_fingerprint_sha256,
        Some(a4n_domain::generation::canonical_json_sha256(&call.input_fingerprint).unwrap())
    );
    assert!(call.request.context_manifest_json.is_some());

    preview_context_aware_chat_request(&mut call.request, 1_000_000, 8192).unwrap();
    assert_eq!(
        call.request
            .messages
            .iter()
            .map(|message| message.content.matches(marker).count())
            .sum::<usize>(),
        1
    );
}
