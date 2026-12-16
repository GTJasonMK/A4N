use a4n_error::AppError;
use a4n_llm_context::LlmContextManifest;
use a4n_llm_provider_contract::provider::{ChatMessage, ChatRequest, LlmTraceContext};
use serde_json::{Value, json};

use super::step::build_agent_loop_step_user_message;
use a4n_domain::source_text_hash as source_content_sha256;
use a4n_llm_context::{
    COMPRESSION_FULL_RAW, LlmContextLedger, LlmContextLedgerPackDraft,
    context_aware_prompt_request_with_history,
};
use a4n_llm_trace::context_aware_chat_request_trace_json;

pub(in crate::optimize) fn build_first_agent_loop_chat_request(
    project_id: i64,
    session_id: Option<i64>,
    workflow: &str,
    system_prompt: a4n_domain::prompt::PromptDefinition,
    base_user_message: &str,
) -> Result<ChatRequest, AppError> {
    build_agent_loop_chat_request(
        project_id,
        session_id,
        workflow,
        system_prompt,
        base_user_message,
        &[],
        1,
    )
}

pub(in crate::optimize) fn build_agent_loop_chat_request(
    project_id: i64,
    session_id: Option<i64>,
    workflow: &str,
    system_prompt: a4n_domain::prompt::PromptDefinition,
    base_user_message: &str,
    observations: &[Value],
    step: usize,
) -> Result<ChatRequest, AppError> {
    let step_user_message = build_agent_loop_step_user_message(observations, step)?;
    let manifest = build_agent_loop_context_manifest(base_user_message)?;
    let mut history = observations
        .iter()
        .enumerate()
        .map(|(index, observation)| {
            serde_json::to_string(
                &json!({"loop_observation": {"sequence": index + 1, "value": observation}}),
            )
            .map(ChatMessage::user)
            .map_err(AppError::Serialization)
        })
        .collect::<Result<Vec<_>, _>>()?;
    history.push(ChatMessage::user(step_user_message.clone()));
    let mut request = context_aware_prompt_request_with_history(
        system_prompt,
        manifest,
        history,
        Some(0.2),
        None,
    )?;
    // The changing step is not a reusable history boundary; retain writes for observations.
    request
        .cache_breakpoints
        .retain(|point| request.messages[point.message_index].content != step_user_message);
    let request = request
        .with_json_schema_response_format(workflow, decision_output_schema(), false)?
        .with_trace_context(LlmTraceContext {
            project_id: Some(project_id),
            root_project_id: None,
            workflow: workflow.to_string(),
            step_key: session_id
                .map(|id| format!("session_{id}_step_{step}"))
                .unwrap_or_else(|| format!("preview_step_{step}")),
            generation_run_id: None,
            workflow_run_id: None,
            call_key: Some(
                session_id
                    .map(|id| format!("session_{id}_step_{step}"))
                    .unwrap_or_else(|| format!("preview_step_{step}")),
            ),
            input_fingerprint_sha256: None,
            context_plan_json: None,
            context_pack_refs_json: None,
        });
    Ok(request)
}

pub(in crate::optimize) fn decision_output_schema() -> Value {
    json!({"type":"object","required":["thought","action","arguments"],"additionalProperties":false,"properties":{
        "thought":{"type":"string","minLength":1,"pattern":"\\S"},"action":{"type":"string","enum":["think","run_tool","final"]},
        "arguments":{"type":"object"},"public_update":{"type":["string","null"]}
    },"allOf":[{"if":{"properties":{"action":{"enum":["think","run_tool"]}}},"then":{"required":["public_update"],"properties":{"public_update":{"type":"string","minLength":1,"pattern":"\\S"}}}}]})
}

#[cfg(test)]
#[test]
fn model_contract_matrix() {
    for name in [
        "content_optimization_agent_loop",
        "content_optimization_chat_agent_loop",
    ] {
        a4n_test_support::model_contract::emit_schema(name, decision_output_schema());
    }
}

fn build_agent_loop_context_manifest(
    base_user_message: &str,
) -> Result<LlmContextManifest, AppError> {
    let base_user_message = base_user_message.trim();
    if base_user_message.is_empty() {
        return Err(AppError::InvalidArgument(
            "Agent Loop 缺少基础任务输入".to_string(),
        ));
    }
    let mut ledger = LlmContextLedger::new();
    let base_hash = source_content_sha256(base_user_message);
    ledger.add_pack(a4n_llm_context::LlmContextLedgerPackInput {
        scope_kind: ("optimization_session").into(),
        pack_kind: ("optimization_agent_base_task").into(),
        source_refs_json: Some(json!({
            "source": "optimization_agent_base_task",
            "content_sha256": base_hash,
        })),
        config_identity_json: json!({
            "ledger_version": "optimization_agent_loop_context_v1",
            "kind": "base_task",
        }),
        required: true,
        stable_prefix: true,
        variants: vec![LlmContextLedgerPackDraft::new(
            COMPRESSION_FULL_RAW,
            json!({"kind": "base_task", "base_task": base_user_message}),
        )],
    })?;
    Ok(ledger.into_manifest(
        String::new(),
        Some(
            "Agent Loop 每步必须只返回严格 JSON 决策对象；action 只能是 think、run_tool 或 final。"
                .to_string(),
        ),
    ))
}

pub(in crate::optimize) fn agent_loop_request_payload(
    request: &ChatRequest,
) -> Result<String, AppError> {
    Ok(serde_json::to_string_pretty(
        &context_aware_chat_request_trace_json(request)?,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use a4n_llm_context::preview_context_aware_chat_request;
    use a4n_llm_provider_contract::provider::{MessageRole, PromptCacheMode};

    fn definition(content: &str) -> a4n_domain::prompt::PromptDefinition {
        let mut value = a4n_domain::prompt::PromptDefinition::text(content.into());
        value
            .messages
            .push(a4n_domain::prompt::PromptMessageDefinition {
                id: "history".into(),
                role: None,
                source: a4n_domain::prompt::PromptMessageSource::History,
            });
        value
    }

    #[test]
    fn loop_appends_full_observations_after_a_frozen_base_and_budget_counts_them() {
        let observations = vec![
            json!({"action": "run_tool", "arguments": {"content": "unique-full-arguments"}, "success": false, "result": {"evidence": "unique-full-evidence"}}),
            json!({"action": "think", "information_gaps": ["next"]}),
        ];
        let build = |history: &[Value], step| {
            let mut request = build_agent_loop_chat_request(
                7,
                Some(11),
                "optimization",
                definition("system rules"),
                "base task",
                history,
                step,
            )
            .unwrap();
            preview_context_aware_chat_request(&mut request, 1_000_000, 8192).unwrap();
            request
                .configure_prompt_cache(
                    "openai-responses",
                    "gpt-5.6-luna",
                    Some(&json!({"prompt_cache_options": {"mode": "explicit"}})),
                    Some(7),
                )
                .unwrap();
            request
        };
        let first = build(&observations[..1], 2);
        let next = build(&observations, 3);
        assert_eq!(
            serde_json::to_value(&first.messages[..3]).unwrap(),
            serde_json::to_value(&next.messages[..3]).unwrap()
        );
        assert!(next.messages.iter().skip(1).all(|message| matches!(
            message.role,
            MessageRole::User
        ) || (matches!(
            message.role,
            MessageRole::System
        )
            && message.content.contains("[A4N_OUTPUT_CONTRACT]"))));
        assert_eq!(
            next.messages
                .iter()
                .filter(|message| matches!(message.role, MessageRole::System))
                .count(),
            2
        );
        assert_eq!(next.cache_mode, Some(PromptCacheMode::Explicit));
        assert_eq!(
            next.messages
                .iter()
                .map(|message| message.content.matches("unique-full-evidence").count())
                .sum::<usize>(),
            1
        );
        let current_step = build_agent_loop_step_user_message(&observations, 3).unwrap();
        assert!(next.cache_breakpoints.iter().any(|point| {
            let mut prefix = next.messages[..point.message_index]
                .iter()
                .map(|message| message.content.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            prefix.push_str(&next.messages[point.message_index].content[..point.byte_offset]);
            prefix.contains("unique-full-evidence")
                && prefix.contains("\"sequence\":2")
                && !prefix.contains(&current_step)
        }));
        assert_eq!(
            next.messages
                .iter()
                .map(|message| message.content.matches("unique-full-arguments").count())
                .sum::<usize>(),
            1
        );
        assert!(!next.messages.last().unwrap().content.contains("tools_used"));
        let mut oversized = build_agent_loop_chat_request(
            7,
            Some(11),
            "optimization",
            definition("system"),
            "base",
            &[json!({"evidence": "x".repeat(10_000)})],
            2,
        )
        .unwrap();
        assert!(preview_context_aware_chat_request(&mut oversized, 5_000, 500).is_err());
    }
}
