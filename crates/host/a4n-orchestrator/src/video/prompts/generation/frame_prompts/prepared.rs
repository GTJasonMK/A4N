use std::collections::HashMap;

use a4n_domain::prompt_language::PromptOutputLanguage;
use serde_json::{Value, json};

use super::{
    ChapterVideoPromptOptions, FRAME_SEGMENT_PLAN_CONTRACT_VERSION, NewChapterVideoPrompt,
    SourceSpan,
};

mod service;

pub(in crate::video) struct PreparedVideoPromptInputs {
    pub(in crate::video) source_metadata: Value,
    pub(in crate::video) source_spans: Vec<SourceSpan>,
    pub(in crate::video) regenerate_existing: bool,
    pub(in crate::video) target_narrative_unit_index: Option<u32>,
    pub(in crate::video) style: String,
    pub(in crate::video) prompt_output_language: PromptOutputLanguage,
    pub(in crate::video) duration_secs: i32,
    pub(in crate::video) aspect_ratio: String,
    pub(in crate::video) project_context: Option<Value>,
    pub(in crate::video) vars: HashMap<String, Value>,
    pub(in crate::video) workflow_run_id: Option<i64>,
}

pub(super) fn video_prompt_variables(
    variables: &HashMap<String, Value>,
    options: &ChapterVideoPromptOptions,
    reference_ids: &Value,
    available_assets: &Value,
) -> HashMap<String, Value> {
    let mut vars = variables.clone();
    vars.insert("style".into(), json!(options.style));
    vars.insert(
        "prompt_output_language".into(),
        json!(options.prompt_output_language.as_str()),
    );
    vars.insert(
        "prompt_output_language_instruction".into(),
        json!(options.prompt_output_language.instruction()),
    );
    vars.insert("duration_secs".into(), json!(options.duration_secs));
    vars.insert("aspect_ratio".into(), json!(options.aspect_ratio));
    vars.insert("reference_image_ids".into(), reference_ids.clone());
    vars.insert("available_video_assets".into(), available_assets.clone());
    vars
}

pub(crate) struct ReusableSegmentPlan {
    pub(super) plan_complete: bool,
    pub(super) draft: NewChapterVideoPrompt,
}

pub(super) const SHARED_SEGMENT_PLAN_TITLE: &str = "视频片段规划";
pub(super) const SHARED_SEGMENT_PLAN_CONTEXT: &str = "视频分段规划";
pub(super) const SHARED_SEGMENT_PLAN_CONTRACT_VERSION: &str = FRAME_SEGMENT_PLAN_CONTRACT_VERSION;
