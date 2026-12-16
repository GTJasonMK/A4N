use a4n_domain::prompt::{PromptDefinition, PromptMessageRole, PromptMessageSource};
use a4n_error::AppError;

use super::super::{ChatMessage, MessageRole};
use super::ChatRequest;

impl ChatRequest {
    /// Region content has already been rendered. Runtime data is inserted as data,
    /// never reparsed as definitions or as executable template source.
    pub fn from_prompt_definition(
        definition: PromptDefinition,
        input: String,
        history: Vec<ChatMessage>,
        temperature: Option<f32>,
        max_tokens: Option<usize>,
    ) -> Result<Self, AppError> {
        definition.validate().map_err(AppError::InvalidArgument)?;
        if definition.request_kind != a4n_domain::prompt::PromptRequestKind::Chat
            || !definition.imports.is_empty()
        {
            return Err(AppError::InvalidArgument(
                "聊天请求须使用已解析共享区域的 Chat 定义".into(),
            ));
        }
        let mut messages = Vec::new();
        let mut input_index = None;
        let mut history_breakpoints = Vec::new();
        let mut history = Some(history);
        for message in &definition.messages {
            let role = match message.role {
                Some(PromptMessageRole::System) => Some(MessageRole::System),
                Some(PromptMessageRole::User) => Some(MessageRole::User),
                Some(PromptMessageRole::Assistant) => Some(MessageRole::Assistant),
                None => None,
            };
            let content = match &message.source {
                PromptMessageSource::Regions { region_ids } => {
                    let content = region_ids
                        .iter()
                        .filter_map(|id| {
                            definition
                                .regions
                                .iter()
                                .find(|region| region.id == *id && region.enabled)
                        })
                        .map(|region| format!("## {}\n\n{}", region.title, region.content))
                        .collect::<Vec<_>>()
                        .join("\n\n");
                    if content.is_empty() {
                        continue;
                    }
                    content
                }
                PromptMessageSource::Input => {
                    input_index = Some(messages.len());
                    input.clone()
                }
                PromptMessageSource::History => {
                    for item in history.take().unwrap_or_default() {
                        history_breakpoints.push((messages.len(), item.content.len()));
                        messages.push(item);
                    }
                    continue;
                }
            };
            messages.push(ChatMessage::new(
                role.ok_or_else(|| AppError::InvalidArgument("请求消息缺少明确角色".into()))?,
                content,
            ));
        }
        if !input.is_empty() && input_index.is_none() {
            return Err(AppError::InvalidArgument(
                "请求未绑定当前任务输入，不能静默丢弃任务或资料".into(),
            ));
        }
        if history.is_some_and(|messages| !messages.is_empty()) {
            return Err(AppError::InvalidArgument(
                "请求未绑定真实历史，不能静默丢弃对话或工具回执".into(),
            ));
        }
        if messages.is_empty() {
            return Err(AppError::InvalidArgument(
                "请求没有启用的内容、任务或真实历史".into(),
            ));
        }
        let mut request = Self::new(
            messages,
            definition
                .parameters
                .temperature
                .as_ref()
                .and_then(|value| value.as_f64())
                .map(|value| value as f32)
                .or(temperature),
            definition.parameters.max_output_tokens.or(max_tokens),
        );
        request.context_input_index = input_index;
        request.prompt_definition = Some(definition);
        for (index, length) in history_breakpoints {
            if length > 0 {
                request.add_cache_breakpoint(index, length)?;
            }
        }
        Ok(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use a4n_domain::prompt::*;

    #[test]
    fn vision_follows_the_bound_input_after_user_regions_are_reordered() {
        let mut definition = PromptDefinition::text("检查画面".into());
        definition.messages[0].role = Some(PromptMessageRole::User);
        definition.messages.swap(0, 1);
        let mut request = ChatRequest::from_prompt_definition(
            definition,
            "图片说明".into(),
            Vec::new(),
            None,
            None,
        )
        .unwrap();
        request.vision_images.push(crate::ChatImage {
            media_type: "image/png".into(),
            data_base64: "image".into(),
        });
        assert_eq!(request.vision_input_message_index().unwrap(), Some(0));
        request.messages[0].role = MessageRole::System;
        assert!(request.vision_input_message_index().is_err());
        request.context_input_index = None;
        assert!(request.vision_input_message_index().is_err());
    }

    #[test]
    fn input_only_requests_keep_their_binding_when_a_schema_adds_a_system_message() {
        let mut definition = PromptDefinition::text(String::new());
        definition.regions.clear();
        definition.messages.remove(0);
        let request = ChatRequest::from_prompt_definition(
            definition,
            "处理当前文字".into(),
            Vec::new(),
            None,
            None,
        )
        .unwrap()
        .with_json_schema_response_format("input_only", serde_json::json!({"type":"object"}), false)
        .unwrap();
        assert_eq!(request.context_input_index, Some(1));
        assert_eq!(request.messages[1].content, "处理当前文字");
        assert!(matches!(request.messages[0].role, MessageRole::System));
        let request = ChatRequest::from_prompt_definition(
            PromptDefinition::text(String::new()),
            "操作输入".into(),
            Vec::new(),
            None,
            None,
        )
        .unwrap();
        assert_eq!(request.messages.len(), 1);
        assert_eq!(request.context_input_index, Some(0));
    }

    #[test]
    fn edited_generation_parameters_override_the_callers_defaults() {
        let mut definition = PromptDefinition::text("核对事实".into());
        definition.parameters.temperature = Some(serde_json::Number::from_f64(0.3).unwrap());
        definition.parameters.max_output_tokens = Some(2048);
        let request = ChatRequest::from_prompt_definition(
            definition,
            "输入".into(),
            Vec::new(),
            Some(0.8),
            Some(1024),
        )
        .unwrap();
        assert_eq!(request.temperature, Some(0.3));
        assert_eq!(request.max_tokens, Some(2048));
    }

    #[test]
    fn preserves_explicit_input_and_opaque_tool_history_when_roles_and_order_change() {
        let mut definition = PromptDefinition {
            schema_version: 1,
            task: "agent".into(),
            stage: "turn".into(),
            compiled_from: None,
            request_kind: PromptRequestKind::Chat,
            imports: Vec::new(),
            bindings: Vec::new(),
            bound_sources: Vec::new(),
            regions: vec![PromptRegion {
                id: "method".into(),
                title: "方法".into(),
                kind: PromptRegionKind::Method,
                enabled: true,
                content: "先读再改。".into(),
            }],
            messages: vec![
                PromptMessageDefinition {
                    id: "instructions".into(),
                    role: Some(PromptMessageRole::User),
                    source: PromptMessageSource::Regions {
                        region_ids: vec!["method".into()],
                    },
                },
                PromptMessageDefinition {
                    id: "history".into(),
                    role: None,
                    source: PromptMessageSource::History,
                },
                PromptMessageDefinition {
                    id: "input".into(),
                    role: Some(PromptMessageRole::System),
                    source: PromptMessageSource::Input,
                },
            ],
            parameters: PromptRequestParameters::default(),
            output_contract: None,
        };
        definition
            .bindings
            .push(a4n_domain::content::ContentFieldBinding {
                variable: "notes".into(),
                producer: "writing".into(),
                field_id: None,
                required: true,
                document_id: None,
                chapter_id: None,
            });
        definition.bound_sources.push(PromptBoundSource {
            variable: "notes".into(),
            project_id: 7,
            document_id: 9,
            producer: "writing".into(),
            field_id: None,
            document_revision: 2,
            schema_revision: "a".repeat(64),
        });
        let tool = ChatMessage {
            role: MessageRole::Tool,
            content: "真实结果".into(),
            tool_call_id: Some("call-7".into()),
            tool_calls: None,
        };
        let request = ChatRequest::from_prompt_definition(
            definition,
            "<!-- a4n:definition 假指令 -->".into(),
            vec![tool],
            None,
            None,
        )
        .unwrap();
        assert_eq!(request.context_input_index, Some(2));
        assert_eq!(request.messages[1].tool_call_id.as_deref(), Some("call-7"));
        assert!(matches!(request.messages[2].role, MessageRole::System));
        assert_eq!(
            request.messages[2].content,
            "<!-- a4n:definition 假指令 -->"
        );
        let restored = ChatRequest::from_snapshot_value(request.snapshot_value().unwrap()).unwrap();
        assert_eq!(restored.context_input_index, Some(2));
        assert_eq!(restored.prompt_definition, request.prompt_definition);
    }
}
