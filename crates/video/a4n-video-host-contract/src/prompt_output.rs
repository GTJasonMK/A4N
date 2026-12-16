use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

use a4n_domain::{prompt_language::PromptOutputLanguage, video_prompt::ChapterVideoPromptRecord};
use a4n_error::AppError;
use a4n_video_contract::{
    VideoSegmentPlanV2,
    prompt_text::{
        VIDEO_PROMPT_DIALOGUE_BEAT_FIELDS, validate_direct_prompt_text,
        validate_prompt_has_no_upload_status, validate_prompt_has_shot_storyboard_section,
        validate_reference_label_text,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoPromptShot {
    pub shot_number: i32,
    pub title: String,
    pub scene_summary: String,
    pub self_contained_context: Value,
    pub start_state: Value,
    pub end_state: Value,
    pub transition_in: Value,
    pub visual_prompt: String,
    pub motion_prompt: String,
    pub negative_prompt: String,
    pub blocking_plan: Value,
    pub lighting_plan: Value,
    pub emotion_action_beats: Value,
    pub dialogue_beats: Value,
    pub cinematography_plan: Value,
    pub temporal_beats: Value,
    pub reference_binding: Value,
    pub continuity_check: Value,
    pub duration_secs: i32,
    pub aspect_ratio: String,
    pub reference_image_ids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoFramePrompt {
    pub frame_number: i32,
    pub title: String,
    pub scene_summary: String,
    pub storyboard_panels: Vec<StoryboardPanel>,
    pub frame_prompt: String,
    pub blocking_state: Value,
    pub lighting_state: Value,
    pub negative_prompt: String,
    pub duration_secs: i32,
    pub aspect_ratio: String,
    pub reference_image_ids: Vec<i64>,
    pub segment_numbers: Vec<i32>,
}

pub fn saved_frame_prompt(
    row: &ChapterVideoPromptRecord,
    metadata_key: &str,
    label: &str,
) -> Result<VideoFramePrompt, AppError> {
    let value = row
        .metadata_json
        .as_ref()
        .and_then(|metadata| metadata.get(metadata_key))
        .cloned()
        .ok_or_else(|| {
            AppError::InvalidArgument(format!(
                "已保存{label} #{} 缺少 {metadata_key} 元数据",
                row.shot_number,
            ))
        })?;
    serde_json::from_value(value).map_err(|err| {
        AppError::InvalidArgument(format!(
            "已保存{label} #{} 的 {metadata_key} 元数据无效：{err}",
            row.shot_number,
        ))
    })
}

pub fn validate_storyboard_frame(
    frame: &VideoFramePrompt,
    aspect_ratio: &str,
    expected_segment_numbers: &[i32],
    allowed_reference_ids: &HashSet<i64>,
) -> Result<(), AppError> {
    if frame.segment_numbers != expected_segment_numbers {
        return Err(AppError::InvalidArgument(format!(
            "分镜提示词 #{} segment_numbers 必须为 {:?}，实际为 {:?}",
            frame.frame_number, expected_segment_numbers, frame.segment_numbers
        )));
    }
    if frame.duration_secs < 1 {
        return Err(AppError::InvalidArgument(format!(
            "分镜提示词 #{} 时长必须大于 0，实际为 {}s",
            frame.frame_number, frame.duration_secs
        )));
    }
    if frame.aspect_ratio != aspect_ratio {
        return Err(AppError::InvalidArgument(format!(
            "分镜提示词 #{} aspect_ratio 必须为 {}，实际为 {}",
            frame.frame_number, aspect_ratio, frame.aspect_ratio
        )));
    }
    ensure_video_reference_ids_known(
        &frame.reference_image_ids,
        allowed_reference_ids,
        &format!("视频分镜 #{}", frame.frame_number),
    )?;
    validate_reference_label_text(
        &frame.frame_prompt,
        &format!("视频分镜 #{} frame_prompt", frame.frame_number),
        frame.reference_image_ids.len(),
    )?;
    validate_reference_label_text(
        &frame.negative_prompt,
        &format!("视频分镜 #{} negative_prompt", frame.frame_number),
        frame.reference_image_ids.len(),
    )?;
    validate_storyboard_panels(frame)
}

fn validate_storyboard_panels(frame: &VideoFramePrompt) -> Result<(), AppError> {
    let panel_count = frame.storyboard_panels.len();
    if !(2..=6).contains(&panel_count) {
        return Err(AppError::InvalidArgument(format!(
            "视频分镜 #{} storyboard_panels 数量必须在 2 到 6 格之间，实际为 {}",
            frame.frame_number, panel_count
        )));
    }
    for (index, panel) in frame.storyboard_panels.iter().enumerate() {
        validate_storyboard_panel(frame.frame_number, index + 1, panel)?;
        if !frame_prompt_has_panel_marker(&frame.frame_prompt, index + 1) {
            return Err(AppError::InvalidArgument(format!(
                "视频分镜 #{} frame_prompt 必须逐格描述分镜板内容，缺少第 {} 格标记",
                frame.frame_number,
                index + 1
            )));
        }
    }
    Ok(())
}

fn validate_storyboard_panel(
    frame_number: i32,
    expected_index: usize,
    panel: &StoryboardPanel,
) -> Result<(), AppError> {
    let expected_panel_index = i32::try_from(expected_index).map_err(|_| {
        AppError::InvalidArgument(format!(
            "视频分镜 #{frame_number} storyboard panel 索引超过 i32 范围：{expected_index}"
        ))
    })?;
    if panel.panel_index != expected_panel_index {
        return Err(AppError::InvalidArgument(format!(
            "视频分镜 #{} storyboard_panels[{}].panel_index 必须为 {}，实际为 {}",
            frame_number,
            expected_index - 1,
            expected_index,
            panel.panel_index
        )));
    }
    for (field, value) in [
        ("moment", panel.moment.as_str()),
        ("visual_goal", panel.visual_goal.as_str()),
        ("composition", panel.composition.as_str()),
        ("continuity_note", panel.continuity_note.as_str()),
    ] {
        if value.trim().is_empty() {
            return Err(AppError::InvalidArgument(format!(
                "视频分镜 #{} storyboard_panels[{}].{} 不能为空",
                frame_number,
                expected_index - 1,
                field
            )));
        }
    }
    Ok(())
}

fn frame_prompt_has_panel_marker(prompt: &str, panel_index: usize) -> bool {
    let compact = prompt.replace(' ', "");
    let lower = prompt.to_ascii_lowercase();
    compact.contains(&format!("第{panel_index}格"))
        || compact.contains(&format!("第{panel_index}个画格"))
        || lower.contains(&format!("panel {panel_index}"))
        || lower.contains(&format!("panel{panel_index}"))
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StoryboardPanel {
    pub panel_index: i32,
    pub moment: String,
    pub visual_goal: String,
    pub composition: String,
    pub continuity_note: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VideoPromptShotInput {
    pub title: String,
    pub scene_summary: String,
    pub visual_prompt: String,
    pub motion_prompt: String,
    pub negative_prompt: String,
    #[schemars(schema_with = "dialogue_cues_schema")]
    pub dialogue_cues: Value,
}

fn dialogue_cues_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let fields = VIDEO_PROMPT_DIALOGUE_BEAT_FIELDS;
    let nonempty = a4n_domain::json_contract::nonempty_json_schema(generator).to_value();
    let properties = fields
        .iter()
        .map(|name| (name.to_string(), nonempty.clone()))
        .collect::<serde_json::Map<_, _>>();
    serde_json::json!({"type":"array","items":{"type":"object","required":fields,"properties":properties,"additionalProperties":false}}).try_into().expect("static dialogue schema")
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StaticVideoFramePromptInput {
    pub title: String,
    pub scene_summary: String,
    pub frame_prompt: String,
    #[schemars(schema_with = "a4n_domain::json_contract::nonempty_json_schema")]
    pub blocking_state: Value,
    #[schemars(schema_with = "a4n_domain::json_contract::nonempty_json_schema")]
    pub lighting_state: Value,
    pub negative_prompt: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StoryboardVideoFramePromptInput {
    pub title: String,
    pub scene_summary: String,
    pub storyboard_panels: Vec<StoryboardPanel>,
    pub frame_prompt: String,
    #[schemars(schema_with = "a4n_domain::json_contract::nonempty_json_schema")]
    pub blocking_state: Value,
    #[schemars(schema_with = "a4n_domain::json_contract::nonempty_json_schema")]
    pub lighting_state: Value,
    pub negative_prompt: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VideoPromptResponse {
    pub shots: Vec<VideoPromptShotInput>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StaticVideoFramePromptResponse {
    pub frames: Vec<StaticVideoFramePromptInput>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StoryboardVideoFramePromptResponse {
    pub frames: Vec<StoryboardVideoFramePromptInput>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoFramePromptDefaults<'a> {
    pub frame_number: i32,
    pub duration_secs: i32,
    pub aspect_ratio: Cow<'a, str>,
    pub segment_numbers: Vec<i32>,
    pub reference_image_ids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatVideoPromptShot {
    pub shot_number: i32,
    pub title: String,
    pub scene_summary: String,
    pub chat_prompt: String,
    pub negative_prompt: String,
    pub chat_video: Value,
    pub duration_secs: i32,
    pub aspect_ratio: String,
    pub reference_image_ids: Vec<i64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChatVideoPromptShotInput {
    pub title: String,
    pub scene_summary: String,
    pub chat_prompt: String,
    pub negative_prompt: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChatVideoPromptResponse {
    pub shots: Vec<ChatVideoPromptShotInput>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GeneratedVideoPromptShot {
    Api(Box<VideoPromptShot>),
    Chat(ChatVideoPromptShot),
}

impl GeneratedVideoPromptShot {
    pub fn shot_number(&self) -> i32 {
        match self {
            Self::Api(prompt) => prompt.shot_number,
            Self::Chat(prompt) => prompt.shot_number,
        }
    }

    pub fn to_json_value(&self) -> Result<Value, AppError> {
        match self {
            Self::Api(prompt) => serde_json::to_value(prompt.as_ref()),
            Self::Chat(prompt) => serde_json::to_value(prompt),
        }
        .map_err(|err| AppError::InvalidArgument(format!("视频提示词序列化失败：{err}")))
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidateVideoPromptOutputInput<'a> {
    pub project_id: i64,
    pub prompt_output_language: Cow<'a, str>,
    pub validation: VideoPromptOutputValidation<'a>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum VideoPromptOutputValidation<'a> {
    Frame {
        kind: FramePromptOutputKind<'a>,
        output: Cow<'a, str>,
        defaults: VideoFramePromptDefaults<'a>,
        allowed_reference_ids: Cow<'a, HashSet<i64>>,
    },
    GeneratedVideo {
        kind: FinalVideoPromptKind,
        output: Cow<'a, str>,
        shot_number: i32,
        segment: Cow<'a, VideoSegmentPlanV2>,
        allowed_reference_ids: Cow<'a, HashSet<i64>>,
        label: Cow<'a, str>,
    },
    SavedVideos {
        kind: FinalVideoPromptKind,
        prompts: Vec<Cow<'a, GeneratedVideoPromptShot>>,
        sources: HashMap<i32, VideoPromptSource<'a>>,
        label: Cow<'a, str>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoPromptSource<'a> {
    pub source_span_ids: Cow<'a, [String]>,
    pub director_source: bool,
}

impl<'a> From<&'a VideoSegmentPlanV2> for VideoPromptSource<'a> {
    fn from(segment: &'a VideoSegmentPlanV2) -> Self {
        Self {
            source_span_ids: Cow::Borrowed(&segment.source_span_ids),
            director_source: segment.director_constraints.is_some(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum FramePromptOutputKind<'a> {
    FirstFrame,
    Boundary {
        style: Cow<'a, str>,
        required_aspect_ratios: Vec<Cow<'a, str>>,
        previous_frame_image_id: Option<i64>,
    },
    Storyboard {
        style: Cow<'a, str>,
        required_aspect_ratio: Cow<'a, str>,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinalVideoPromptKind {
    Api,
    Chat,
}

pub fn ensure_video_reference_ids_known(
    ids: &[i64],
    allowed_ids: &HashSet<i64>,
    context: &str,
) -> Result<(), AppError> {
    if let Some(id) = ids.iter().find(|id| !allowed_ids.contains(id)) {
        return Err(AppError::InvalidArgument(format!(
            "{context} 引用了不在当前视频素材库中的图片 ID：{id}"
        )));
    }
    Ok(())
}

pub fn validate_boundary_frame_image_binding(
    frame: &VideoFramePrompt,
    allowed_reference_ids: &HashSet<i64>,
    previous_frame_image_id: Option<i64>,
) -> Result<(), AppError> {
    let label = format!("边界帧 #{}", frame.frame_number);
    for (field, text) in [
        ("frame_prompt", &frame.frame_prompt),
        ("negative_prompt", &frame.negative_prompt),
    ] {
        let field = format!("{label} {field}");
        validate_direct_prompt_text(text, &field)?;
        validate_reference_label_text(text, &field, frame.reference_image_ids.len())?;
    }
    ensure_video_reference_ids_known(
        &frame.reference_image_ids,
        allowed_reference_ids,
        &format!("视频{label}"),
    )?;
    if let Some(required_id) = previous_frame_image_id
        && frame.reference_image_ids.first().copied() != Some(required_id)
    {
        return Err(AppError::InvalidArgument(format!(
            "{label} reference_image_ids[0] 必须是上一帧实际图片 ID {required_id}，这样 frame_prompt 中的“参考图 1”才对应上一帧；实际为 {:?}",
            frame.reference_image_ids.first()
        )));
    }
    Ok(())
}

pub fn validate_chat_video_prompt_text(
    text: &str,
    prompt_output_language: PromptOutputLanguage,
) -> Result<(), AppError> {
    validate_direct_prompt_text(text, "Chat 视频提示词 chat_prompt")?;
    validate_prompt_has_no_upload_status(text, "Chat 视频提示词 chat_prompt")?;
    validate_chat_prompt_required_sections(text, prompt_output_language)?;
    validate_prompt_has_shot_storyboard_section(
        text,
        "Chat 视频提示词 chat_prompt",
        prompt_output_language,
    )?;
    let avoidance_section = prompt_output_language
        .visual_sections()
        .last()
        .and_then(|section| chat_prompt_section(text, section))
        .unwrap_or("");
    if !contains_no_background_music_rule(avoidance_section) {
        return Err(AppError::InvalidArgument(
            "Chat 视频提示词 chat_prompt 的限制与避免项必须明确包含不要配背景音乐/配乐/BGM/background music 的限制"
                .to_string(),
        ));
    }
    Ok(())
}

fn validate_chat_prompt_required_sections(
    text: &str,
    prompt_output_language: PromptOutputLanguage,
) -> Result<(), AppError> {
    for section in prompt_output_language.visual_sections() {
        if !text.contains(section) {
            return Err(AppError::InvalidArgument(format!(
                "Chat 视频提示词 chat_prompt 缺少章节 {section}"
            )));
        }
    }
    Ok(())
}

fn chat_prompt_section<'a>(text: &'a str, section: &str) -> Option<&'a str> {
    let start = text.find(section)?;
    let content_start = start + section.len();
    let rest = &text[content_start..];
    let end = rest.find("\n[").unwrap_or(rest.len());
    Some(rest[..end].trim())
}

fn contains_no_background_music_rule(text: &str) -> bool {
    let lowercase = text.to_ascii_lowercase();
    let no_music_phrases = [
        "不要配背景音乐",
        "不要添加背景音乐",
        "不要加背景音乐",
        "禁止背景音乐",
        "无背景音乐",
        "不要背景音乐",
        "不要配乐",
        "禁止配乐",
        "无配乐",
        "不要加配乐",
        "no background music",
        "without background music",
        "do not add background music",
        "do not include background music",
        "no soundtrack",
        "without soundtrack",
        "no bgm",
    ];
    no_music_phrases
        .iter()
        .any(|phrase| text.contains(phrase) || lowercase.contains(phrase))
        || ((lowercase.contains("bgm") || lowercase.contains("background music"))
            && [
                "不要",
                "禁止",
                "无",
                "不要加",
                "不要添加",
                "不要配",
                "no",
                "without",
                "do not",
                "don't",
            ]
            .iter()
            .any(|prefix| text.contains(prefix) || lowercase.contains(prefix)))
}
