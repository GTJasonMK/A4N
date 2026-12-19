use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

use a4n_domain::{
    image::{
        IMAGE_GENERATION_SOURCE_VIDEO_BOUNDARY_FRAME_PROMPT,
        IMAGE_GENERATION_SOURCE_VIDEO_TAIL_FRAME_CAPTURE, image_generation_prompt_id,
        image_generation_shot_number, image_generation_source, image_generation_source_hash,
    },
    media::GeneratedImageReferenceRecord,
    prompt_language::{PromptOutputLanguage, metadata_matches_prompt_output_language},
    source_spans::metadata_source_content_sha256,
    video_prompt::{self as chapter_video_prompt, ChapterVideoPromptRecord},
};
use a4n_error::AppError;
use a4n_video_contract::{
    chapter_generation::expected_contract_version, prompt_text::reference_asset_summary,
    video_execution_segment_identity_matches, video_execution_segment_lineage_matches,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub fn available_video_image_ids(
    available_assets: &Value,
    extra_ids: &[i64],
) -> Result<HashSet<i64>, AppError> {
    let mut ids = HashSet::new();
    let mut seen_extra_ids = HashSet::new();
    for (index, id) in extra_ids.iter().copied().enumerate() {
        if id <= 0 {
            return Err(AppError::InvalidArgument(format!(
                "reference_image_ids[{index}] 必须为正整数"
            )));
        }
        if !seen_extra_ids.insert(id) {
            return Err(AppError::InvalidArgument(format!(
                "reference_image_ids 包含重复 ID：{id}"
            )));
        }
        ids.insert(id);
    }

    let items = available_assets.as_array().ok_or_else(|| {
        AppError::InvalidArgument("available_assets 必须是视频素材数组".to_string())
    })?;
    let mut seen_asset_ids = HashSet::new();
    for (index, item) in items.iter().enumerate() {
        let id = item
            .get("image_id")
            .and_then(Value::as_i64)
            .ok_or_else(|| {
                AppError::InvalidArgument(format!(
                    "available_assets[{index}].image_id 必须为正整数"
                ))
            })?;
        if id <= 0 {
            return Err(AppError::InvalidArgument(format!(
                "available_assets[{index}].image_id 必须为正整数"
            )));
        }
        if !seen_asset_ids.insert(id) {
            return Err(AppError::InvalidArgument(format!(
                "available_assets 包含重复图片 ID：{id}"
            )));
        }
        ids.insert(id);
    }
    Ok(ids)
}

pub fn video_generation_asset_fingerprint(
    reference_image_ids: &[i64],
    video_library_image_ids: &[i64],
    available_assets: &Value,
) -> Value {
    let available_assets_json = available_assets.to_string();
    json!({
        "schema_version": 1,
        "reference_image_ids": reference_image_ids,
        "video_library_image_ids": video_library_image_ids,
        "available_assets_sha256": a4n_domain::source_text_hash(&available_assets_json),
    })
}

pub fn reference_slots_for_frame(
    reference_slot_count: usize,
    first_slot_role: Option<&str>,
) -> Value {
    Value::Array(
        (0..reference_slot_count)
            .map(|index| {
                let slot_index = index + 1;
                let role = if slot_index == 1 {
                    first_slot_role.unwrap_or("material_reference")
                } else {
                    "material_reference"
                };
                json!({
                    "slot_index": slot_index,
                    "slot_label": format!("参考图 {slot_index}"),
                    "role": role,
                    "purpose": if role == "previous_boundary_frame" {
                        "上一帧实际画面连续性约束"
                    } else {
                        "人物、场景、道具或风格一致性约束"
                    }
                })
            })
            .collect(),
    )
}

pub fn frame_prompt_available_assets_context(available_assets: &Value) -> Result<Value, AppError> {
    let items = available_assets.as_array().ok_or_else(|| {
        AppError::InvalidArgument("视频帧提示词 available_assets 必须是数组".to_string())
    })?;
    Ok(Value::Array(
        items.iter().map(reference_asset_summary).collect(),
    ))
}

pub fn frame_prompts_for_execution(
    rows: Vec<ChapterVideoPromptRecord>,
    language: PromptOutputLanguage,
    execution_identity: &Value,
) -> Vec<ChapterVideoPromptRecord> {
    rows.into_iter()
        .filter(|row| {
            metadata_matches_prompt_output_language(row.metadata_json.as_ref(), language)
                && video_execution_segment_lineage_matches(
                    row.metadata_json.as_ref(),
                    execution_identity,
                )
        })
        .collect()
}

pub fn frame_prompt_row_matches_video_input_contract(
    row: &ChapterVideoPromptRecord,
    workflow_mode: &str,
    prompt_type: &str,
    source_prompt_type: &str,
    execution_identity: &Value,
) -> bool {
    if row.workflow_mode != workflow_mode || row.prompt_type != prompt_type {
        return false;
    }
    let Some(metadata) = row.metadata_json.as_ref() else {
        return false;
    };
    let Some(version) = expected_contract_version(workflow_mode, prompt_type) else {
        return false;
    };
    metadata.get("contract_version").and_then(Value::as_str) == Some(version)
        && metadata.get("source_prompt_type").and_then(Value::as_str) == Some(source_prompt_type)
        && video_execution_segment_identity_matches(Some(metadata), execution_identity)
}

pub fn boundary_frame_image_ids(
    rows: &[&ChapterVideoPromptRecord],
    images_by_descending_id: impl IntoIterator<Item = GeneratedImageReferenceRecord>,
) -> HashMap<i32, i64> {
    let prompt_numbers: HashMap<_, _> = rows.iter().map(|row| (row.id, row.shot_number)).collect();
    let source_hashes: HashMap<_, _> = rows
        .iter()
        .filter_map(|row| {
            metadata_source_content_sha256(row.metadata_json.as_ref())
                .map(|hash| (row.shot_number, hash))
        })
        .collect();
    let mut ids = HashMap::new();
    for image in images_by_descending_id {
        let metadata = image.metadata_json.as_ref();
        let number = match image_generation_source(metadata) {
            Some(IMAGE_GENERATION_SOURCE_VIDEO_BOUNDARY_FRAME_PROMPT) => {
                image_generation_prompt_id(metadata).and_then(|id| prompt_numbers.get(&id).copied())
            }
            Some(IMAGE_GENERATION_SOURCE_VIDEO_TAIL_FRAME_CAPTURE) => {
                image_generation_shot_number(metadata)
                    .and_then(|shot| shot.checked_add(1))
                    .filter(|number| {
                        source_hashes.get(number).is_some_and(|hash| {
                            image_generation_source_hash(metadata) == Some(*hash)
                        })
                    })
            }
            _ => None,
        };
        if let Some(number) = number {
            ids.entry(number).or_insert(image.id);
        }
    }
    ids
}

#[derive(Clone, Copy)]
pub struct PromptGenerationContextForWorkflow<'a> {
    pub expected_workflow_mode: &'a str,
    pub prompt_type: &'a str,
    pub source_metadata: &'a Value,
    pub style: &'a str,
    pub aspect_ratio: &'a str,
    pub reference_ids: &'a Value,
    pub generation_asset_fingerprint: Option<&'a Value>,
    pub source_prompt_type: Option<&'a str>,
    pub video_execution_identity: &'a Value,
    pub prompt_output_language: PromptOutputLanguage,
}

impl PromptGenerationContextForWorkflow<'_> {
    pub fn matches_frame_image_source(&self, row: &ChapterVideoPromptRecord) -> bool {
        prompt_resume_context_matches(row, self.source_metadata, self.style, self.aspect_ratio)
            && metadata_matches_prompt_output_language(
                row.metadata_json.as_ref(),
                self.prompt_output_language,
            )
            && self.source_prompt_type.is_some_and(|source_type| {
                frame_prompt_row_matches_video_input_contract(
                    row,
                    self.expected_workflow_mode,
                    self.prompt_type,
                    source_type,
                    self.video_execution_identity,
                )
            })
    }
}

pub fn prompt_resume_context_matches(
    row: &ChapterVideoPromptRecord,
    source_metadata: &Value,
    style: &str,
    aspect_ratio: &str,
) -> bool {
    if row.style.as_deref() != Some(style) || row.aspect_ratio.as_deref() != Some(aspect_ratio) {
        return false;
    }
    let saved = metadata_source_content_sha256(row.metadata_json.as_ref());
    let current = source_metadata["content_sha256"].as_str();
    saved
        .map(str::trim)
        .zip(current.map(str::trim))
        .is_some_and(|(saved, current)| !current.is_empty() && saved == current)
}

pub fn prompt_matches_generation_context_for_workflow(
    row: &ChapterVideoPromptRecord,
    context: PromptGenerationContextForWorkflow<'_>,
) -> bool {
    let expected_storage_workflow_mode =
        if context.prompt_type == chapter_video_prompt::PROMPT_TYPE_FRAME_SEGMENT_PLAN {
            chapter_video_prompt::WORKFLOW_MODE_SHARED_SEGMENT_PLAN
        } else {
            context.expected_workflow_mode
        };
    if row.prompt_type != context.prompt_type
        || row.workflow_mode != expected_storage_workflow_mode
        || row.style.as_deref() != Some(context.style)
        || row.aspect_ratio.as_deref() != Some(context.aspect_ratio)
    {
        return false;
    }
    let Some(metadata) = row.metadata_json.as_ref() else {
        return false;
    };
    let Some(expected_source) = context
        .source_metadata
        .get("content_sha256")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    else {
        return false;
    };
    let matches_source = metadata
        .get("source")
        .and_then(|source| source.get("content_sha256"))
        .and_then(Value::as_str)
        == Some(expected_source);
    if !matches_source {
        return false;
    }
    let Some(expected_contract) =
        expected_contract_version(expected_storage_workflow_mode, context.prompt_type)
    else {
        return false;
    };
    if metadata.get("contract_version").and_then(Value::as_str) != Some(expected_contract) {
        return false;
    }
    if a4n_domain::prompt_language::prompt_type_uses_prompt_output_language(context.prompt_type)
        && !metadata_matches_prompt_output_language(
            row.metadata_json.as_ref(),
            context.prompt_output_language,
        )
    {
        return false;
    }
    if prompt_type_uses_generation_assets(context.prompt_type) {
        let Some(expected_fingerprint) = context.generation_asset_fingerprint else {
            return false;
        };
        if metadata.get("generation_asset_fingerprint") != Some(expected_fingerprint) {
            return false;
        }
    }
    if context.prompt_type == chapter_video_prompt::PROMPT_TYPE_VIDEO
        && context.expected_workflow_mode == chapter_video_prompt::WORKFLOW_MODE_CHAT_VIDEO
        && !reference_ids_match(
            metadata.get("generation_reference_image_ids"),
            context.reference_ids,
        )
    {
        return false;
    }
    if !a4n_video_contract::video_execution_segment_identity_matches(
        Some(metadata),
        context.video_execution_identity,
    ) {
        return false;
    }

    context.source_prompt_type.is_none_or(|expected| {
        metadata.get("source_prompt_type").and_then(Value::as_str) == Some(expected)
    })
}

fn prompt_type_uses_generation_assets(prompt_type: &str) -> bool {
    matches!(
        prompt_type,
        chapter_video_prompt::PROMPT_TYPE_FRAME
            | chapter_video_prompt::PROMPT_TYPE_FIRST_FRAME
            | chapter_video_prompt::PROMPT_TYPE_CHAT_VIDEO_FRAME
            | chapter_video_prompt::PROMPT_TYPE_STORYBOARD
            | chapter_video_prompt::PROMPT_TYPE_VIDEO
    )
}

pub fn reference_ids_match(stored: Option<&Value>, expected: &Value) -> bool {
    reference_ids_from_value(stored) == reference_ids_from_value(Some(expected))
}

fn reference_ids_from_value(value: Option<&Value>) -> Option<Vec<i64>> {
    value?
        .as_array()?
        .iter()
        .map(Value::as_i64)
        .collect::<Option<Vec<_>>>()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepareVideoPromptContextInput<'a> {
    pub project_id: i64,
    pub rendered_rules: String,
    pub context: VideoPromptContext<'a>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum VideoPromptContext<'a> {
    Segment {
        chapter_summary: Option<Cow<'a, str>>,
        style: Cow<'a, str>,
        shot: Map<String, Value>,
        duration_secs: i32,
        aspect_ratio: String,
    },
    Frame {
        input: FramePromptMaterials<'a>,
        mode: FramePromptMode<'a>,
    },
    Final {
        input: FinalPromptMaterials<'a>,
        mode: FinalPromptMode,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum FramePromptMode<'a> {
    Boundary { current_frame: Cow<'a, Value> },
    FirstFrame,
    Storyboard { current_frame: Cow<'a, Value> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinalPromptMode {
    Boundary,
    FirstFrame,
    Chat,
    Storyboard,
}

impl FinalPromptMode {
    pub fn call_key(self, shot_number: i32) -> String {
        format!("{}:shot:{shot_number}:draft", self.prompt_name())
    }

    pub fn from_workflow(
        mode: a4n_video_contract::VideoSegmentWorkflowModeV1,
    ) -> Result<Self, AppError> {
        use a4n_video_contract::VideoSegmentWorkflowModeV1;
        match mode {
            VideoSegmentWorkflowModeV1::BoundaryFrames => Ok(Self::Boundary),
            VideoSegmentWorkflowModeV1::FirstFrameChain => Ok(Self::FirstFrame),
            VideoSegmentWorkflowModeV1::ChatVideo => Ok(Self::Chat),
            VideoSegmentWorkflowModeV1::Storyboard => Ok(Self::Storyboard),
            VideoSegmentWorkflowModeV1::ReferenceMedia => Err(AppError::InvalidArgument(
                "参考媒体方案应直接使用参考媒体生成入口".into(),
            )),
        }
    }

    pub fn prompt_name(self) -> &'static str {
        match self {
            Self::Boundary => "chapter_video_prompt",
            Self::FirstFrame => "chapter_video_first_frame_video_prompt",
            Self::Chat => "chapter_video_chat_prompt",
            Self::Storyboard => "chapter_video_storyboard_video_prompt",
        }
    }

    pub fn frame_kind(self) -> super::frame_generation::FramePromptKind {
        use super::frame_generation::FramePromptKind;
        match self {
            Self::Boundary | Self::Chat => FramePromptKind::Boundary,
            Self::FirstFrame => FramePromptKind::FirstFrame,
            Self::Storyboard => FramePromptKind::Storyboard,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Boundary => "视频提示词",
            Self::FirstFrame => "首帧串联视频提示词",
            Self::Chat => "Chat 视频提示词",
            Self::Storyboard => "分镜视频提示词",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FramePromptMaterials<'a> {
    pub chapter_summary: Option<Cow<'a, str>>,
    pub chapter_analysis: Option<Cow<'a, Value>>,
    pub segment_plan: Cow<'a, Value>,
    pub available_assets: Cow<'a, Value>,
    pub style: Cow<'a, str>,
    pub prompt_output_language: Cow<'a, str>,
    pub aspect_ratio: Cow<'a, str>,
    pub reference_ids: Cow<'a, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinalPromptMaterials<'a> {
    pub common: FramePromptMaterials<'a>,
    pub frame_prompts: Cow<'a, Value>,
    pub current_segment: Cow<'a, Value>,
    pub previous_completed_shot: Option<Cow<'a, Value>>,
    pub duration_secs: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedVideoPromptContext {
    pub instruction: String,
    pub payload: String,
}
