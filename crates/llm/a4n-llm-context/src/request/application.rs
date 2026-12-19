use std::collections::HashMap;

use a4n_domain::source_text_hash;
use a4n_error::AppError;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::{
    COMPRESSION_FULL_RAW, LlmContextLedger, LlmContextLedgerPackDraft, LlmContextLedgerPackInput,
    LlmContextManifest,
};
use super::context_aware_prompt_request;
use a4n_llm_provider_contract::provider::{ChatRequest, LlmTraceContext};

/// Business-owned parameters for a JSON model call rendered by the Host.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContextAwareJsonPromptDraft {
    pub prompt_name: String,
    pub assembly_call_key: String,
    pub variables: HashMap<String, Value>,
    pub context_manifest: LlmContextManifest,
    pub temperature: Option<f32>,
    pub output_schema: Value,
    pub trace_context: LlmTraceContext,
}

impl ContextAwareJsonPromptDraft {
    pub fn into_request(
        self,
        definition: a4n_domain::prompt::PromptDefinition,
    ) -> Result<ChatRequest, AppError> {
        Ok(
            context_aware_prompt_request(
                definition,
                self.context_manifest,
                self.temperature,
                None,
            )?
            .with_prompt_assembly_key(self.assembly_call_key)
            .with_json_schema_response_format(self.prompt_name, self.output_schema, false)?
            .with_trace_context(self.trace_context),
        )
    }
}

#[derive(Debug, Clone)]
pub struct ContextAwareJsonLlmRequestInput {
    pub project_id: i64,
    pub workflow_run_id: Option<i64>,
    pub workflow: String,
    pub step_key: String,
    pub scope_kind: String,
    pub pack_kind: String,
    pub source_refs_json: Option<Value>,
    pub config_json: Value,
    pub stable_context_json: Value,
    pub dynamic_user_prompt: String,
    pub temperature: Option<f32>,
    pub call_key: Option<String>,
}

pub fn context_aware_system_user_llm_request(
    system_prompt: a4n_domain::prompt::PromptDefinition,
    input: ContextAwareJsonLlmRequestInput,
) -> Result<ChatRequest, String> {
    let stable_context_sha256 = source_text_hash(
        &serde_json::to_string(&input.stable_context_json)
            .map_err(|error| format!("LLM 稳定上下文序列化失败: {error}"))?,
    );
    let dynamic_user_sha256 = source_text_hash(&input.dynamic_user_prompt);
    let mut source_refs = input.source_refs_json.unwrap_or_else(|| json!({}));
    if let Some(map) = source_refs.as_object_mut() {
        map.insert(
            "stable_context_sha256".to_string(),
            json!(stable_context_sha256),
        );
    }

    let mut ledger = LlmContextLedger::new();
    ledger
        .add_pack(LlmContextLedgerPackInput {
            scope_kind: (&input.scope_kind).into(),
            pack_kind: (&input.pack_kind).into(),
            source_refs_json: Some(source_refs),
            config_identity_json: input.config_json,
            required: true,
            stable_prefix: true,
            variants: vec![LlmContextLedgerPackDraft::new(
                COMPRESSION_FULL_RAW,
                input.stable_context_json,
            )],
        })
        .map_err(|error| error.to_string())?;
    let manifest = ledger.into_manifest(
        input.dynamic_user_prompt,
        Some(
            "只返回当前任务规定结构的合法 JSON，不要输出 Markdown、代码块、解释文字或额外字段。"
                .to_string(),
        ),
    );
    let fingerprint = source_text_hash(
        &serde_json::to_string(&json!({
            "workflow": &input.workflow,
            "step_key": &input.step_key,
            "stable_context_sha256": stable_context_sha256,
            "dynamic_user_sha256": dynamic_user_sha256,
            "temperature": input.temperature,
        }))
        .map_err(|error| format!("LLM 请求 fingerprint 序列化失败: {error}"))?,
    );

    Ok(
        context_aware_prompt_request(system_prompt, manifest, input.temperature, None)
            .map_err(|error| error.to_string())?
            .with_trace_context(LlmTraceContext {
                project_id: Some(input.project_id),
                root_project_id: None,
                workflow: input.workflow,
                step_key: input.step_key,
                generation_run_id: None,
                workflow_run_id: input.workflow_run_id,
                call_key: input.call_key,
                input_fingerprint_sha256: Some(fingerprint),
                context_plan_json: None,
                context_pack_refs_json: None,
            }),
    )
}

pub fn context_aware_system_user_json_llm_request(
    system_prompt: a4n_domain::prompt::PromptDefinition,
    input: ContextAwareJsonLlmRequestInput,
) -> Result<ChatRequest, String> {
    Ok(context_aware_system_user_llm_request(system_prompt, input)?.with_json_response_format())
}

pub fn chat_request_with_workflow_run_id(
    mut request: ChatRequest,
    workflow_run_id: i64,
) -> ChatRequest {
    if let Some(trace_context) = request.trace_context.as_mut() {
        trace_context.workflow_run_id = Some(workflow_run_id);
    }
    request
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request_input() -> ContextAwareJsonLlmRequestInput {
        ContextAwareJsonLlmRequestInput {
            project_id: 7,
            workflow_run_id: Some(11),
            workflow: "profile_sync".to_string(),
            step_key: "extract".to_string(),
            scope_kind: "project".to_string(),
            pack_kind: "profile_sync_source_context".to_string(),
            source_refs_json: Some(json!({"chapter_ids": [3]})),
            config_json: json!({"schema_version": 1}),
            stable_context_json: json!({"chapter": {"id": 3, "content": "潮汐城"}}),
            dynamic_user_prompt: "提取角色档案".to_string(),
            temperature: Some(0.2),
            call_key: Some("profile_sync:extract".to_string()),
        }
    }

    #[test]
    fn builds_context_manifest_fingerprint_and_trace() {
        let request = context_aware_system_user_llm_request(
            a4n_domain::prompt::PromptDefinition::text("system".into()),
            request_input(),
        )
        .expect("request should build");
        let manifest = request
            .context_manifest_json
            .as_ref()
            .expect("context manifest should exist");
        let trace = request
            .trace_context
            .as_ref()
            .expect("trace context should exist");

        assert_eq!(manifest["packs"][0]["scope_kind"], "project");
        assert_eq!(
            manifest["packs"][0]["pack_kind"],
            "profile_sync_source_context"
        );
        assert_eq!(
            manifest["packs"][0]["variants"].as_array().unwrap().len(),
            1
        );
        assert!(
            !manifest["output_contract"]
                .as_str()
                .unwrap()
                .contains("JSON 对象")
        );
        assert!(
            request.response_format.is_none(),
            "普通构造器也允许任务要求 JSON 数组"
        );
        assert_eq!(trace.project_id, Some(7));
        assert_eq!(trace.workflow_run_id, Some(11));
        assert_eq!(trace.call_key.as_deref(), Some("profile_sync:extract"));
        assert_eq!(
            trace.input_fingerprint_sha256.as_deref().map(str::len),
            Some(64)
        );
    }

    #[test]
    fn json_builder_and_workflow_run_rebind_preserve_request_contract() {
        let request = context_aware_system_user_json_llm_request(
            a4n_domain::prompt::PromptDefinition::text("system".into()),
            request_input(),
        )
        .expect("JSON request should build");
        let request = chat_request_with_workflow_run_id(request, 29);

        assert!(request.response_format.is_some());
        assert_eq!(
            request
                .trace_context
                .as_ref()
                .and_then(|trace| trace.workflow_run_id),
            Some(29)
        );
    }

    #[test]
    fn worker_json_draft_preserves_the_prepared_request_contract() {
        let definition = a4n_domain::prompt::PromptDefinition::text("system".into());
        let request = context_aware_system_user_llm_request(definition.clone(), request_input())
            .expect("request should build");
        let manifest =
            serde_json::from_value(request.context_manifest_json.clone().unwrap()).unwrap();
        let trace = request.trace_context.clone().unwrap();
        let schema = json!({"type": "object", "properties": {"answer": {"type": "string"}}, "required": ["answer"], "additionalProperties": false});
        let draft = ContextAwareJsonPromptDraft {
            prompt_name: "extract".into(),
            assembly_call_key: "profile_sync::extract".into(),
            variables: HashMap::new(),
            context_manifest: manifest,
            temperature: request.temperature,
            output_schema: schema.clone(),
            trace_context: trace,
        };
        let decoded: ContextAwareJsonPromptDraft =
            serde_json::from_slice(&serde_json::to_vec(&draft).unwrap()).unwrap();
        let actual = decoded.into_request(definition).unwrap();
        let expected = request
            .with_prompt_assembly_key("profile_sync::extract")
            .with_json_schema_response_format("extract", schema, false)
            .unwrap();
        assert_eq!(
            actual.snapshot_value().unwrap(),
            expected.snapshot_value().unwrap()
        );
    }
}
