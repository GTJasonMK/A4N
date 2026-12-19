use std::collections::HashMap;

use a4n_domain::prompt_language::PromptOutputLanguage;
use serde_json::Value;

use super::{FRAME_SEGMENT_PLAN_CONTRACT_VERSION, NewChapterVideoPrompt, SourceSpan};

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

pub(crate) struct ReusableSegmentPlan {
    pub(super) plan_complete: bool,
    pub(super) draft: NewChapterVideoPrompt,
}

pub(super) const SHARED_SEGMENT_PLAN_TITLE: &str = "视频片段规划";
pub(super) const SHARED_SEGMENT_PLAN_CONTEXT: &str = "视频分段规划";
pub(super) const SHARED_SEGMENT_PLAN_CONTRACT_VERSION: &str = FRAME_SEGMENT_PLAN_CONTRACT_VERSION;
