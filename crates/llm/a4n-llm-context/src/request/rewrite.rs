use super::super::contracts::{LlmContextManifest, PlannedContextPack};
use super::super::manifest::render_context_manifest_user_content_with_cache_boundary;
use a4n_error::AppError;
use a4n_llm_provider_contract::provider::{ChatMessage, ChatRequest, MessageRole};

pub fn replace_request_user_content_from_manifest(
    request: &mut ChatRequest,
    manifest: &LlmContextManifest,
    selected_packs: &[PlannedContextPack],
) -> Result<(), AppError> {
    let user_index = request.context_input_index.ok_or_else(|| {
        AppError::InvalidArgument("LLM 上下文 manifest 缺少显式任务输入绑定".into())
    })?;
    if request.messages.get(user_index).is_none_or(|message| {
        matches!(message.role, MessageRole::Tool)
            || message.tool_calls.is_some()
            || message.tool_call_id.is_some()
    }) {
        return Err(AppError::InvalidArgument(
            "上下文输入绑定无效，不能覆盖工具调用或真实回执".into(),
        ));
    }
    let (user_content, stable_prefix_lens) =
        render_context_manifest_user_content_with_cache_boundary(manifest, selected_packs)?;
    request.messages[user_index].content = user_content;
    request
        .cache_breakpoints
        .retain(|point| point.message_index != user_index);
    for boundary in stable_prefix_lens {
        request.add_cache_breakpoint(user_index, boundary)?;
    }
    Ok(())
}

pub fn context_manifest_dynamic_messages(
    request: &ChatRequest,
    manifest: &LlmContextManifest,
) -> Result<Vec<ChatMessage>, AppError> {
    let mut preview = request.clone();
    replace_request_user_content_from_manifest(&mut preview, manifest, &[])?;
    Ok(preview
        .messages
        .into_iter()
        .enumerate()
        .filter(|(index, message)| {
            Some(*index) == request.context_input_index
                || !matches!(message.role, MessageRole::System)
        })
        .map(|(_, message)| message)
        .collect())
}
