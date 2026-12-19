use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

use a4n_domain::source_spans::{SourceSpan, source_span_context_excerpt, source_spans_for_content};
use a4n_domain::{prompt_language::PromptOutputLanguage, source_text_hash};
use a4n_error::AppError;
use a4n_llm_context::{
    COMPRESSION_FULL_RAW, LlmContextLedger, LlmContextLedgerPackDraft, LlmContextLedgerPackInput,
    LlmContextManifest,
};
use a4n_video_contract::VideoExecutionShotV3;
use a4n_video_host_contract::prompt_context::{
    PrepareVideoPromptContextInput, PreparedVideoPromptContext, VideoPromptContext,
};
use serde_json::{Value, json};

pub struct VideoContextPreviousOutput<'a> {
    pub pack_kind: &'a str,
    pub source_name: &'a str,
    pub parsed_output: &'a Value,
}

const VIDEO_CONTEXT_SCOPE: &str = "chapter";
const VIDEO_CONTEXT_LEDGER_VERSION: &str = "video_context_ledger_v1";

pub fn build_video_context_packs(
    content: &str,
    previous_outputs: &[VideoContextPreviousOutput<'_>],
    project_context: Option<&Value>,
    dynamic_user_content: String,
) -> Result<LlmContextManifest, AppError> {
    let mut ledger = LlmContextLedger::new();
    let content_sha256 = source_text_hash(content);
    ledger.add_pack(LlmContextLedgerPackInput {
        scope_kind: VIDEO_CONTEXT_SCOPE.into(),
        pack_kind: "video_chapter_source".into(),
        source_refs_json: Some(json!({"content_sha256": content_sha256})),
        config_identity_json: json!({
            "ledger_version": VIDEO_CONTEXT_LEDGER_VERSION,
            "kind": "chapter_source_public",
            "content_sha256": content_sha256
        }),
        required: true,
        stable_prefix: true,
        variants: vec![LlmContextLedgerPackDraft::new(
            COMPRESSION_FULL_RAW,
            json!({"content": content}),
        )],
    })?;
    for output in previous_outputs {
        ledger.add_pack(LlmContextLedgerPackInput {
            scope_kind: VIDEO_CONTEXT_SCOPE.into(),
            pack_kind: output.pack_kind.into(),
            source_refs_json: Some(json!({"source_name": output.source_name})),
            config_identity_json: json!({
                "ledger_version": VIDEO_CONTEXT_LEDGER_VERSION,
                "source_name": output.source_name,
                "pack_kind": output.pack_kind,
            }),
            required: true,
            stable_prefix: true,
            variants: vec![LlmContextLedgerPackDraft::new(
                COMPRESSION_FULL_RAW,
                output.parsed_output.clone(),
            )],
        })?;
    }
    if let Some(context) = project_context.filter(|value| {
        !value.is_null()
            && !value.as_array().is_some_and(Vec::is_empty)
            && !value.as_object().is_some_and(serde_json::Map::is_empty)
    }) {
        ledger.add_pack(LlmContextLedgerPackInput {
            scope_kind: VIDEO_CONTEXT_SCOPE.into(),
            pack_kind: "video_project_context".into(),
            source_refs_json: None,
            config_identity_json: json!({"ledger_version": VIDEO_CONTEXT_LEDGER_VERSION, "kind": "project_context"}),
            required: true,
            stable_prefix: true,
            variants: vec![LlmContextLedgerPackDraft::new(COMPRESSION_FULL_RAW, context.clone())],
        })?;
    }
    Ok(ledger.into_manifest(dynamic_user_content, None))
}

pub(super) fn video_prompt_variables(
    variables: &HashMap<String, Value>,
    style: &str,
    language: PromptOutputLanguage,
    duration_secs: i32,
    aspect_ratio: &str,
    reference_ids: &Value,
    available_assets: &Value,
) -> HashMap<String, Value> {
    let mut vars = variables.clone();
    vars.insert("style".into(), json!(style));
    vars.insert("prompt_output_language".into(), json!(language.as_str()));
    vars.insert(
        "prompt_output_language_instruction".into(),
        json!(language.instruction()),
    );
    vars.insert("duration_secs".into(), json!(duration_secs));
    vars.insert("aspect_ratio".into(), json!(aspect_ratio));
    vars.insert("reference_image_ids".into(), reference_ids.clone());
    vars.insert("available_video_assets".into(), available_assets.clone());
    vars
}

pub fn prepare_segment_plan_user_context(
    project_id: i64,
    rendered_rules: String,
    chapter_summary: Option<&str>,
    style: &str,
    shot: &VideoExecutionShotV3,
) -> Result<PreparedVideoPromptContext, AppError> {
    let director = &shot.director_constraints;
    let Value::Object(shot_json) = serde_json::to_value(shot)? else {
        return Err(AppError::InvalidArgument("镜头投影必须为 JSON 对象".into()));
    };
    crate::prompt_context::prepare_prompt_context(&PrepareVideoPromptContextInput {
        project_id,
        rendered_rules,
        context: VideoPromptContext::Segment {
            chapter_summary: chapter_summary.map(Cow::Borrowed),
            style: Cow::Borrowed(style),
            shot: shot_json,
            duration_secs: director
                .video_duration_secs()
                .map_err(AppError::InvalidArgument)?,
            aspect_ratio: director
                .frame
                .aspect_ratio()
                .map_err(AppError::InvalidArgument)?,
        },
    })
}

pub(super) fn scoped_source(
    content: &str,
    chapter_id: i64,
    chapter_number: i32,
    source_span_ids: &[String],
) -> Result<(String, Vec<SourceSpan>), AppError> {
    let spans = source_spans_for_content(chapter_id, chapter_number, content);
    let selected = select_source_spans(
        &spans,
        &source_span_ids.iter().map(String::as_str).collect(),
    )?;
    let text =
        source_span_context_excerpt(content, &selected).map_err(AppError::InvalidArgument)?;
    Ok((text, selected))
}

fn select_source_spans(
    source_spans: &[SourceSpan],
    ids: &HashSet<&str>,
) -> Result<Vec<SourceSpan>, AppError> {
    let selected = source_spans
        .iter()
        .filter(|span| ids.contains(span.id.as_str()))
        .cloned()
        .collect::<Vec<_>>();
    if selected.len() != ids.len() {
        return Err(AppError::InvalidArgument(
            "视频输入引用了不存在的原文片段".into(),
        ));
    }
    Ok(selected)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_selection_rejects_a_partially_missing_scope() {
        let spans = a4n_domain::source_spans::source_spans_for_content(1, 1, "打开门。走进屋。");
        let valid = HashSet::from([spans[0].id.as_str()]);
        assert_eq!(select_source_spans(&spans, &valid).unwrap().len(), 1);
        let invalid = HashSet::from([spans[0].id.as_str(), "missing"]);
        assert!(select_source_spans(&spans, &invalid).is_err());
    }
}
