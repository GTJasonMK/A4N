//! Provider 侧视频提示词文本纯规则（无 DB、无 Host IO）。

use a4n_domain::prompt_language::PromptOutputLanguage;
use a4n_error::AppError;
pub use density::{PromptTextKind, prompt_density_rule, required_min_prompt_text};
pub use references::*;
pub use sections::*;
use serde::{Deserialize, Serialize};

mod density;
mod references;
mod sections;

pub const MIN_PROVIDER_VISUAL_PROMPT_CHARS: usize = 100;

/// 与 motion prompt 下限一致（单一来源）。
pub const MIN_PROVIDER_MOTION_PROMPT_CHARS: usize = 60;
/// 帧提示词下限。
pub const MIN_FRAME_PROMPT_CHARS: usize = 80;

pub const VIDEO_PROMPT_DIALOGUE_BEAT_FIELDS: &[&str] = &[
    "speaker",
    "line",
    "delivery",
    "visible_action",
    "listener_reaction",
    "timing",
];

/// 视频提示词文本违规分类。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderPromptTextViolation {
    Empty,
    TooShort {
        min_chars: usize,
        actual_chars: usize,
    },
    DictionaryLike,
    PreviewPlaceholder,
    InternalWorkflowTerm(&'static str),
    UploadStatusTerm(&'static str),
    StaleSection(&'static str),
    DuplicateMotionTimeline,
    MissingRequiredSection(&'static str),
    DirectPrompt(String),
}

pub const INTERNAL_VIDEO_PROMPT_TERMS: &[&str] = &[
    "首帧串联",
    "串联规则",
    "自动采集",
    "系统采集",
    "供系统",
    "上一段视频",
    "上一段尾帧",
    "下一段首帧",
    "provider",
    "供应商请求",
    "image 字段",
    "first_frame_image_url",
    "generated_image #",
];

/// 校验 provider 模型文本；失败时带 prompt_id 文案。
pub fn validate_provider_model_text<'a>(
    value: &'a str,
    field: &str,
    prompt_id: i64,
    prompt_output_language: PromptOutputLanguage,
    min_chars: usize,
) -> Result<&'a str, String> {
    validate_provider_model_text_for_context(
        value,
        field,
        &format!("视频提示词 #{prompt_id}"),
        prompt_output_language,
        min_chars,
    )
}

pub fn validate_provider_model_text_for_context<'a>(
    value: &'a str,
    field: &str,
    context: &str,
    prompt_output_language: PromptOutputLanguage,
    min_chars: usize,
) -> Result<&'a str, String> {
    let text = value.trim();
    if let Some(violation) =
        provider_prompt_text_violation(text, field, prompt_output_language, min_chars)
    {
        return Err(provider_prompt_text_error(context, field, violation));
    }
    Ok(text)
}

/// 检测 provider 提示词违规（不含 prompt_id 文案包装）。
pub fn provider_prompt_text_violation(
    text: &str,
    field: &str,
    prompt_output_language: PromptOutputLanguage,
    min_chars: usize,
) -> Option<ProviderPromptTextViolation> {
    let text = text.trim();
    if text.is_empty() {
        return Some(ProviderPromptTextViolation::Empty);
    }
    let char_count = text.chars().count();
    if contains_dictionary_like_prompt_text(text) {
        return Some(ProviderPromptTextViolation::DictionaryLike);
    }
    if text.contains("请求预览占位") {
        return Some(ProviderPromptTextViolation::PreviewPlaceholder);
    }
    if let Some(term) = internal_video_workflow_term(text) {
        return Some(ProviderPromptTextViolation::InternalWorkflowTerm(term));
    }
    if let Some(term) = video_prompt_upload_status_term(text) {
        return Some(ProviderPromptTextViolation::UploadStatusTerm(term));
    }
    if let Some(section) = video_prompt_stale_section_for_language(field, text) {
        return Some(ProviderPromptTextViolation::StaleSection(section));
    }
    if field == "motion_prompt" && video_motion_prompt_has_temporal_storyboard(text) {
        return Some(ProviderPromptTextViolation::DuplicateMotionTimeline);
    }
    if char_count < min_chars {
        return Some(ProviderPromptTextViolation::TooShort {
            min_chars,
            actual_chars: char_count,
        });
    }
    if let Some(section) =
        video_prompt_missing_required_section_for_language(field, text, prompt_output_language)
    {
        return Some(ProviderPromptTextViolation::MissingRequiredSection(section));
    }
    if let Err(err) = validate_direct_prompt_text(text, field) {
        return Some(ProviderPromptTextViolation::DirectPrompt(err.to_string()));
    }
    None
}

/// 将违规转为带 prompt_id 的错误文案。
fn provider_prompt_text_error(
    context: &str,
    field: &str,
    violation: ProviderPromptTextViolation,
) -> String {
    match violation {
        ProviderPromptTextViolation::Empty => format!("{context} 缺少 {field}"),
        ProviderPromptTextViolation::TooShort {
            min_chars,
            actual_chars,
        } => format!(
            "{context} 的 {field} 过短，至少需要 {min_chars} 个字符，当前 {actual_chars} 个字符；请重新生成或补全视频提示词"
        ),
        ProviderPromptTextViolation::DictionaryLike => format!(
            "{context} 的 {field} 包含 JSON/字典结构片段，请重新生成或改写为自然语言提示词后再生成视频"
        ),
        ProviderPromptTextViolation::PreviewPlaceholder => {
            format!("{context} 的 {field} 包含请求预览占位文本，请保存完整提示词后再生成视频")
        }
        ProviderPromptTextViolation::InternalWorkflowTerm(term) => format!(
            "{context} 的 {field} 包含视频生成内部流程说明“{term}”，请重新生成或改写为只描述画面和动作的自然语言提示词后再生成视频"
        ),
        ProviderPromptTextViolation::UploadStatusTerm(term) => format!(
            "{context} 的 {field} 包含上传状态说明“{term}”，请优化或重新生成为只描述实际起点、输入帧画面或上一段尾态的自然语言提示词后再生成视频"
        ),
        ProviderPromptTextViolation::StaleSection(section) => format!(
            "{context} 的 {field} 使用旧版视频提示词章节 {section}，请重新生成或优化为当前格式后再生成视频"
        ),
        ProviderPromptTextViolation::DuplicateMotionTimeline => format!(
            "{context} 的 motion_prompt 不应重复镜头分镜；请把镜头分镜、连续性和尾态只保留在 visual_prompt 中，motion_prompt 只写运镜、动作和表演补充"
        ),
        ProviderPromptTextViolation::MissingRequiredSection(section) => {
            format!("{context} 的 {field} 缺少必需章节 {section}，请重新生成或补全视频提示词")
        }
        ProviderPromptTextViolation::DirectPrompt(message) => message,
    }
}

pub fn contains_dictionary_like_prompt_text(text: &str) -> bool {
    text.contains('{')
        || text.contains('}')
        || text.contains("[{")
        || text.contains("}]")
        || text.contains("\":")
        || text.contains("':")
}

fn internal_video_workflow_term(text: &str) -> Option<&'static str> {
    let normalized = text.to_ascii_lowercase();
    INTERNAL_VIDEO_PROMPT_TERMS
        .iter()
        .copied()
        .find(|term| normalized.contains(term))
}

pub const API_PROMPT_UPLOAD_STATUS_TERMS: &[&str] = &[
    "无输入首帧",
    "没有输入首帧",
    "无输入图片",
    "没有输入图片",
    "无输入尾帧",
    "没有输入尾帧",
    "无首帧",
    "没有首帧",
    "无首帧图",
    "没有首帧图",
    "无尾帧",
    "没有尾帧",
    "无尾帧图",
    "没有尾帧图",
    "无上传图片",
    "本段无上传图片",
    "没有上传图片",
    "无参考图",
    "没有参考图",
    "仅依赖文字描述",
];

pub fn required_text(value: String, field: &str) -> Result<String, AppError> {
    let text = value.trim();
    if text.is_empty() {
        return Err(AppError::InvalidArgument(format!("{field} 不能为空")));
    }
    Ok(text.to_string())
}

pub fn validate_optional_prompt_text(value: &str, field: &str) -> Result<(), AppError> {
    let text = value.trim();
    if contains_dictionary_like_prompt_text(text) {
        return Err(AppError::InvalidArgument(format!(
            "{field} 不能包含 JSON、字典、数组或字段名片段"
        )));
    }
    validate_direct_prompt_text(text, field)?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InsertedSegmentDraft {
    pub title: String,
    pub scene_summary: String,
    pub visual_prompt: String,
    pub motion_prompt: String,
    pub negative_prompt: String,
}

impl InsertedSegmentDraft {
    pub fn parse_and_validate(
        raw: &str,
        prompt_output_language: a4n_domain::prompt_language::PromptOutputLanguage,
    ) -> Result<Self, a4n_error::AppError> {
        let draft: Self = serde_json::from_str(raw.trim()).map_err(|error| {
            a4n_error::AppError::InvalidArgument(format!("插入片段草稿 JSON 无效: {error}"))
        })?;
        draft.validate(prompt_output_language)
    }

    pub fn validate(
        self,
        prompt_output_language: a4n_domain::prompt_language::PromptOutputLanguage,
    ) -> Result<Self, a4n_error::AppError> {
        validate_inserted_segment_draft(self, prompt_output_language)
    }
}

fn validate_inserted_segment_draft(
    mut draft: InsertedSegmentDraft,
    prompt_output_language: PromptOutputLanguage,
) -> Result<InsertedSegmentDraft, AppError> {
    draft.title = required_text(draft.title, "插入片段草稿 title")?;
    draft.scene_summary = required_text(draft.scene_summary, "插入片段草稿 scene_summary")?;
    draft.visual_prompt = provider_prompt_text(
        draft.visual_prompt,
        "visual_prompt",
        prompt_output_language,
        MIN_PROVIDER_VISUAL_PROMPT_CHARS,
    )?;
    draft.motion_prompt = provider_prompt_text(
        draft.motion_prompt,
        "motion_prompt",
        prompt_output_language,
        MIN_PROVIDER_MOTION_PROMPT_CHARS,
    )?;
    draft.negative_prompt = required_text(draft.negative_prompt, "插入片段草稿 negative_prompt")?;
    validate_optional_prompt_text(&draft.negative_prompt, "插入片段草稿 negative_prompt")?;
    Ok(draft)
}

fn provider_prompt_text(
    value: String,
    field_key: &str,
    prompt_output_language: PromptOutputLanguage,
    min_chars: usize,
) -> Result<String, AppError> {
    validate_provider_model_text_for_context(
        &value,
        field_key,
        "插入片段草稿",
        prompt_output_language,
        min_chars,
    )
    .map(str::to_string)
    .map_err(AppError::InvalidArgument)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hard_prompt_text_violations_take_priority_over_length() {
        let dictionary_violation = provider_prompt_text_violation(
            r#"{"visual_prompt":"test"}"#,
            "visual_prompt",
            PromptOutputLanguage::ZhCn,
            MIN_PROVIDER_VISUAL_PROMPT_CHARS,
        );
        assert_eq!(
            dictionary_violation,
            Some(ProviderPromptTextViolation::DictionaryLike)
        );

        let upload_status_violation = provider_prompt_text_violation(
            "没有输入首帧",
            "visual_prompt",
            PromptOutputLanguage::ZhCn,
            MIN_PROVIDER_VISUAL_PROMPT_CHARS,
        );
        assert_eq!(
            upload_status_violation,
            Some(ProviderPromptTextViolation::UploadStatusTerm(
                "没有输入首帧"
            ))
        );

        let short_natural_violation = provider_prompt_text_violation(
            "镜头缓慢推进",
            "visual_prompt",
            PromptOutputLanguage::ZhCn,
            MIN_PROVIDER_VISUAL_PROMPT_CHARS,
        );
        assert!(matches!(
            short_natural_violation,
            Some(ProviderPromptTextViolation::TooShort { .. })
        ));
    }
}
