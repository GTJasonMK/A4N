//! Versioned prompt values shared by editing, compilation and execution.

use std::collections::HashSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::json_contract::CustomOutputContract;

pub const PROMPT_DEFINITION_VERSION: u32 = 1;

#[derive(Debug, Clone, Default, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PromptRequestKind {
    #[default]
    Chat,
    Component,
    Image,
    Video,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PromptRegionImport {
    pub id: String,
    pub prompt_name: String,
    pub region_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PromptBoundSource {
    pub variable: String,
    pub project_id: i64,
    pub document_id: i64,
    pub producer: String,
    pub field_id: Option<String>,
    pub document_revision: i64,
    pub schema_revision: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PromptRegionKind {
    Goal,
    Method,
    Style,
    Reference,
    Task,
    Output,
    Example,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PromptRegion {
    pub id: String,
    pub title: String,
    pub kind: PromptRegionKind,
    pub enabled: bool,
    pub content: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PromptMessageRole {
    System,
    User,
    Assistant,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PromptMessageSource {
    Regions { region_ids: Vec<String> },
    Input,
    History,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PromptMessageDefinition {
    pub id: String,
    pub role: Option<PromptMessageRole>,
    pub source: PromptMessageSource,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PromptRequestParameters {
    pub temperature: Option<serde_json::Number>,
    pub max_output_tokens: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PromptDefinition {
    pub schema_version: u32,
    pub task: String,
    pub stage: String,
    #[serde(default)]
    #[schemars(extend("readOnly" = true))]
    pub compiled_from: Option<String>,
    #[serde(default)]
    pub request_kind: PromptRequestKind,
    #[serde(default)]
    pub imports: Vec<PromptRegionImport>,
    #[serde(default)]
    pub bindings: Vec<crate::content::ContentFieldBinding>,
    #[serde(default)]
    #[schemars(extend("readOnly" = true))]
    pub bound_sources: Vec<PromptBoundSource>,
    pub regions: Vec<PromptRegion>,
    pub messages: Vec<PromptMessageDefinition>,
    pub parameters: PromptRequestParameters,
    pub output_contract: Option<CustomOutputContract>,
}

impl PromptDefinition {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != PROMPT_DEFINITION_VERSION {
            return Err(format!("不支持的提示词定义版本：{}", self.schema_version));
        }
        validate_key(&self.task, "功能")?;
        validate_key(&self.stage, "阶段")?;
        if let Some(name) = &self.compiled_from {
            validate_key(name, "编译来源")?;
        }
        crate::content::ContentFieldBinding::validate_all(&self.bindings)?;
        let mut bound_variables = HashSet::new();
        for source in &self.bound_sources {
            if !bound_variables.insert(&source.variable)
                || source.project_id <= 0
                || source.document_id <= 0
                || source.document_revision <= 0
                || source.schema_revision.len() != 64
                || !source
                    .schema_revision
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit())
                || !self.bindings.iter().any(|binding| {
                    binding.variable == source.variable
                        && binding.producer == source.producer
                        && binding.field_id == source.field_id
                })
            {
                return Err("编译后的资料来源缺少有效身份、版本或对应绑定".into());
            }
        }
        if self.imports.len() > 64 || self.bindings.len() > 64 {
            return Err("共享引用与资料绑定各不能超过 64 项".into());
        }
        if self.request_kind == PromptRequestKind::Component
            && (!self.messages.is_empty()
                || self.parameters != PromptRequestParameters::default()
                || self.output_contract.is_some())
        {
            return Err(
                "共享组件只定义区域与资料绑定；消息、生成参数和输出结构由实际请求维护".into(),
            );
        }
        if matches!(
            self.request_kind,
            PromptRequestKind::Image | PromptRequestKind::Video
        ) && (self.messages.len() != 1
            || self.messages[0].role != Some(PromptMessageRole::User)
            || !matches!(self.messages[0].source, PromptMessageSource::Regions { .. })
            || self.parameters != PromptRequestParameters::default()
            || self.output_contract.is_some())
        {
            return Err("媒体提示词使用一条区域正文消息；模型参数由图片或视频配置维护".into());
        }
        if self.regions.len() > 64
            || (self.regions.is_empty() && self.request_kind != PromptRequestKind::Chat)
        {
            return Err("提示词最多包含 64 个区域；共享组件和媒体正文至少需要一个区域".into());
        }
        if self.messages.len() > 64
            || (self.request_kind != PromptRequestKind::Component && self.messages.is_empty())
        {
            return Err("请求须包含 1 到 64 个消息定义；共享组件可以不定义消息".into());
        }
        let mut region_ids = HashSet::new();
        let mut enabled = false;
        let mut bytes = 0usize;
        for region in &self.regions {
            validate_key(&region.id, "区域 ID")?;
            if !region_ids.insert(region.id.as_str()) {
                return Err(format!("区域 ID 重复：{}", region.id));
            }
            if region.title.trim().is_empty()
                || region.title.chars().count() > 120
                || region.title.chars().any(char::is_control)
            {
                return Err(format!(
                    "区域 {} 的名称须为 1 到 120 个字且不能换行",
                    region.id
                ));
            }
            if region.enabled && region.content.trim().is_empty() {
                return Err(format!("区域 {} 内容不能为空", region.id));
            }
            bytes = bytes.saturating_add(region.content.len());
            enabled |= region.enabled;
        }
        let has_runtime_input = self.request_kind == PromptRequestKind::Chat
            && self.messages.iter().any(|message| {
                matches!(
                    message.source,
                    PromptMessageSource::Input | PromptMessageSource::History
                )
            });
        if (!enabled && !has_runtime_input) || bytes > 1_000_000 {
            return Err("请求至少需要一个启用区域或运行时输入，总正文不能超过 1000000 字节".into());
        }
        let mut imported_ids = HashSet::new();
        for import in &self.imports {
            validate_key(&import.id, "共享区域 ID")?;
            validate_key(&import.prompt_name, "共享模板名")?;
            if import.region_ids.is_empty() {
                return Err("共享引用必须明确选择区域".into());
            }
            for id in &import.region_ids {
                validate_key(id, "共享区域键")?;
                let id = format!("{}.{}", import.id, id);
                if region_ids.contains(id.as_str()) || !imported_ids.insert(id) {
                    return Err("共享区域 ID 与已有区域重复".into());
                }
            }
        }
        let mut message_ids = HashSet::new();
        let mut used = HashSet::new();
        let mut input_count = 0;
        let mut history_count = 0;
        for message in &self.messages {
            validate_key(&message.id, "消息 ID")?;
            if !message_ids.insert(message.id.as_str()) {
                return Err(format!("消息 ID 重复：{}", message.id));
            }
            if matches!(message.source, PromptMessageSource::History) != message.role.is_none() {
                return Err(
                    "真实历史须保留原始角色，role 必须为 null；其他消息必须明确角色".into(),
                );
            }
            match &message.source {
                PromptMessageSource::Regions { region_ids: ids } => {
                    if ids.is_empty() {
                        return Err(format!("消息 {} 至少需要一个区域", message.id));
                    }
                    for id in ids {
                        if !region_ids.contains(id.as_str()) && !imported_ids.contains(id) {
                            return Err(format!("消息 {} 引用了不存在的区域：{id}", message.id));
                        }
                        if !used.insert(id.as_str()) {
                            return Err(format!("同一请求重复引用区域：{id}"));
                        }
                    }
                }
                PromptMessageSource::Input => input_count += 1,
                PromptMessageSource::History => history_count += 1,
            }
        }
        if input_count > 1 || history_count > 1 {
            return Err("当前输入和真实历史在同一请求中各只能引用一次".into());
        }
        for region in self
            .regions
            .iter()
            .filter(|region| region.enabled && self.request_kind != PromptRequestKind::Component)
        {
            if !used.contains(region.id.as_str()) {
                return Err(format!("启用区域 {} 未加入请求消息", region.id));
            }
        }
        if self.parameters.temperature.as_ref().is_some_and(|value| {
            value
                .as_f64()
                .is_none_or(|value| !(0.0..=2.0).contains(&value))
        }) || self.parameters.max_output_tokens == Some(0)
        {
            return Err("温度须在 0 到 2 之间，输出 token 上限须大于 0".into());
        }
        if let Some(contract) = &self.output_contract {
            contract.validate()?;
        }
        Ok(())
    }

    pub fn text(content: String) -> Self {
        let enabled = !content.trim().is_empty();
        Self {
            schema_version: PROMPT_DEFINITION_VERSION,
            task: "inline".into(),
            stage: "text".into(),
            compiled_from: None,
            request_kind: PromptRequestKind::Chat,
            imports: Vec::new(),
            bindings: Vec::new(),
            bound_sources: Vec::new(),
            regions: vec![PromptRegion {
                id: "instructions".into(),
                title: "任务说明".into(),
                kind: PromptRegionKind::Method,
                enabled,
                content,
            }],
            messages: vec![
                PromptMessageDefinition {
                    id: "instructions".into(),
                    role: Some(PromptMessageRole::System),
                    source: PromptMessageSource::Regions {
                        region_ids: vec!["instructions".into()],
                    },
                },
                PromptMessageDefinition {
                    id: "input".into(),
                    role: Some(PromptMessageRole::User),
                    source: PromptMessageSource::Input,
                },
            ],
            parameters: PromptRequestParameters::default(),
            output_contract: None,
        }
    }
}

pub fn validate_key(value: &str, label: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > 120
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.:-".contains(&byte))
    {
        return Err(format!(
            "{label} 须为 1 到 120 个 ASCII 字母、数字、下划线、点、冒号或连字符"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn definition() -> PromptDefinition {
        PromptDefinition {
            schema_version: 1,
            task: "blueprint".into(),
            stage: "world".into(),
            compiled_from: None,
            request_kind: PromptRequestKind::Chat,
            imports: Vec::new(),
            bindings: Vec::new(),
            bound_sources: Vec::new(),
            regions: vec![PromptRegion {
                id: "goal".into(),
                title: "角色与目标".into(),
                kind: PromptRegionKind::Goal,
                enabled: true,
                content: "建立有代价和限制的世界规则。".into(),
            }],
            messages: vec![PromptMessageDefinition {
                id: "instructions".into(),
                role: Some(PromptMessageRole::System),
                source: PromptMessageSource::Regions {
                    region_ids: vec!["goal".into()],
                },
            }],
            parameters: PromptRequestParameters::default(),
            output_contract: None,
        }
    }

    #[test]
    fn validates_region_identity_and_real_message_slots() {
        let mut value = definition();
        value.validate().unwrap();
        value.regions.push(value.regions[0].clone());
        assert!(value.validate().unwrap_err().contains("重复"));
        value.regions.pop();
        value.messages.push(value.messages[0].clone());
        value.messages[1].id = "another".into();
        assert!(value.validate().unwrap_err().contains("重复引用"));
        value.messages[1].source = PromptMessageSource::Input;
        value.validate().unwrap();
        value.messages.push(PromptMessageDefinition {
            id: "input2".into(),
            ..value.messages[1].clone()
        });
        assert!(value.validate().unwrap_err().contains("各只能引用一次"));
    }

    #[test]
    fn rejects_unused_enabled_regions_and_invalid_limits() {
        let mut value = definition();
        value.regions[0].id = "renamed".into();
        assert!(value.validate().unwrap_err().contains("不存在"));
        value = definition();
        value.parameters.max_output_tokens = Some(0);
        assert!(value.validate().is_err());
        value.parameters.max_output_tokens = Some(2048);
        value.parameters.temperature = Some(serde_json::Number::from_f64(2.001).unwrap());
        assert!(value.validate().is_err());
    }
}
