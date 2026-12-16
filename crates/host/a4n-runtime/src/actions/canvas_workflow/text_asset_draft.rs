use a4n_api_contract::canvas::{CanvasTextAssetDraftInput, CanvasTextAssetDraftSummary};
use a4n_api_contract::request_preview::ModelRequestPreview;
use a4n_error::AppError;
use a4n_llm_provider_contract::provider::{ChatRequest, LlmTraceContext};

use crate::{
    AppState,
    actions::request_preview::{
        ChatRequestStepInput, ChatRequestStepWithBudgetInput, chat_request_step_with_budget,
        model_request_preview,
    },
    dynamic_llm,
};

pub async fn preview_canvas_text_asset_draft_request(
    state: &AppState,
    user_id: i64,
    input: CanvasTextAssetDraftInput,
) -> Result<ModelRequestPreview, AppError> {
    let request = build_request(state, user_id, &input).await?;
    let model = state
        .dynamic_llm_provider_for_profile()
        .map_err(|error| AppError::LlmError(error.to_string()))?
        .resolve_llm_config(input.llm_config_id)
        .await
        .map_err(|error| AppError::LlmError(error.to_string()))?;
    let budget = dynamic_llm::resolve_effective_llm_preview_budget_for_config(model, &request)
        .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
    let step = chat_request_step_with_budget(ChatRequestStepWithBudgetInput {
        step: ChatRequestStepInput {
            key: "text_asset_draft".to_string(),
            title: "项目文本素材草稿请求".to_string(),
            prompt_name: Some("canvas_text_asset_draft".into()),
            state: "ready".to_string(),
            note: None,
            request,
        },
        model_context_tokens: budget.max_context_tokens,
        output_token_reserve: budget.output_token_reserve,
        budget_note: Some(format!(
            "预览模型={}；上下文={}",
            budget.model_name, budget.max_context_tokens
        )),
    })
    .map_err(AppError::InvalidArgument)?;
    Ok(model_request_preview(
        "canvas_text_asset_draft",
        "项目文本素材 AI 草稿请求预览",
        vec![step],
    ))
}

pub async fn generate_canvas_text_asset_draft(
    state: &AppState,
    user_id: i64,
    input: CanvasTextAssetDraftInput,
) -> Result<CanvasTextAssetDraftSummary, AppError> {
    let request = build_request(state, user_id, &input).await?;
    let response = state
        .dynamic_llm_provider_for_profile()
        .map_err(|error| AppError::LlmError(error.to_string()))?
        .chat_with_config_id(input.llm_config_id, request)
        .await?;
    let content = a4n_llm_provider_contract::validate_text_response(&response)?.to_string();
    Ok(CanvasTextAssetDraftSummary { content })
}

#[test]
fn model_contract_matrix_text_asset_boundary() {
    use a4n_llm_provider_contract::{ChatMessage, ChatResponse};
    for (scenario, content, finish, expected) in [
        ("valid", "素材正文", Some("stop"), true),
        ("empty", " \n", Some("stop"), false),
        ("missing-finish", "正文", None, false),
        ("truncated", "正文", Some("length"), false),
        ("refusal", "正文", Some("content_filter"), false),
    ] {
        let response = ChatResponse {
            message: ChatMessage::assistant(content),
            usage: None,
            finish_reason: finish.map(str::to_string),
            reasoning_content: None,
        };
        a4n_test_support::model_contract::assert_case(
            "canvas_text_asset_draft",
            "runtime-text",
            "output",
            scenario,
            serde_json::json!(expected),
            serde_json::json!(a4n_llm_provider_contract::validate_text_response(&response).is_ok()),
            serde_json::json!({"validator":"validate_text_response"}),
        );
    }
}

async fn build_request(
    state: &AppState,
    user_id: i64,
    input: &CanvasTextAssetDraftInput,
) -> Result<ChatRequest, AppError> {
    crate::actions::access::verify_project_editor(state, user_id, input.project_id).await?;
    let instruction = input.instruction.trim();
    if instruction.is_empty() {
        return Err(AppError::InvalidArgument("AI 草稿指令不能为空".to_string()));
    }
    let source = match (input.source_asset_id, input.source_version) {
        (Some(asset_id), Some(version)) => {
            let versions = state
                .project_text_asset_application()
                .list_text_asset_versions(
                    user_id,
                    a4n_api_contract::canvas::ListCanvasTextAssetVersionsInput {
                        project_id: input.project_id,
                        asset_id,
                    },
                )
                .await?;
            let version = versions
                .into_iter()
                .find(|candidate| candidate.version == version)
                .ok_or_else(|| {
                    AppError::NotFound(format!("文本素材版本不存在: {asset_id}/{version}"))
                })?;
            Some(version.content)
        }
        (None, None) => None,
        _ => {
            return Err(AppError::InvalidArgument(
                "素材来源必须同时指定素材 ID 和版本".to_string(),
            ));
        }
    };
    let user_prompt = serde_json::json!({"task":{"name":"canvas_text_asset_draft"}, "instruction":instruction, "source":source}).to_string();
    let definition = a4n_api_contract::prompt::PromptRenderPort::render_request_definition(
        state,
        "canvas.text_asset_draft",
        "canvas_text_asset_draft",
        &std::collections::HashMap::new(),
        Some(input.project_id),
    )
    .await?;
    Ok(
        ChatRequest::from_prompt_definition(definition, user_prompt, Vec::new(), None, None)?
            .with_trace_context(LlmTraceContext {
                project_id: Some(input.project_id),
                root_project_id: None,
                workflow: "canvas_text_asset_draft".to_string(),
                step_key: "generate".to_string(),
                generation_run_id: None,
                workflow_run_id: None,
                call_key: Some(format!("project_{}:text_asset_draft", input.project_id)),
                input_fingerprint_sha256: None,
                context_plan_json: None,
                context_pack_refs_json: None,
            }),
    )
}
