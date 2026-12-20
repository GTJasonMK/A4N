use std::{borrow::Cow, collections::HashMap};

use a4n_domain::video_prompt::PreparedVideoPromptGenerationTrace;
use a4n_error::AppError;
use a4n_video_contract::{
    VIDEO_EXECUTION_CONTRACT_EPOCH, VideoExecutionSceneV3, VideoSegmentPlanV2,
    VideoShootingScriptIdentityV1, video_segment_identities,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::model_call::{VideoModelCall, VideoModelValidator};
use super::preparation::VideoPromptMaterialSource;

mod projection;

pub use projection::video_projection_from_shooting_script;

pub const VIDEO_SEGMENT_PLAN_WORKFLOW_KIND: &str = "video_segment_plan";
pub const VIDEO_SEGMENT_PLAN_SHOT_PREFIX: &str = "video_segment_plan.shot.";
pub const VIDEO_SEGMENT_PLAN_PROMPT_NAME: &str = "chapter_video_segment_plan";
pub const VIDEO_SEGMENT_PLAN_PROGRESS_MESSAGE: &str = "正在规划视频片段";

pub fn video_segment_plan_execution_identity(
    source: &VideoShootingScriptIdentityV1,
    segments: &[VideoSegmentPlanV2],
    style: &str,
    duration_secs: i32,
    aspect_ratio: &str,
) -> Result<Value, String> {
    Ok(json!({
        "contract_epoch": VIDEO_EXECUTION_CONTRACT_EPOCH,
        "shooting_script_identity": source,
        "segment_identities": video_segment_identities(segments)?,
        "source_content_sha256": source.source_content_sha256,
        "style_sha256": a4n_domain::source_text_hash(style),
        "duration_secs": duration_secs,
        "aspect_ratio": aspect_ratio,
    }))
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GenerateVideoSegmentPlanInput<'a> {
    pub project_id: i64,
    pub chapter_id: i64,
    pub workflow_run_id: i64,
    pub style: Cow<'a, str>,
    pub prompt_output_language: Cow<'a, str>,
    pub duration_secs: i32,
    pub aspect_ratio: Cow<'a, str>,
    pub source_metadata: Cow<'a, Value>,
    pub source: VideoPromptMaterialSource<'a>,
    pub variables: Cow<'a, HashMap<String, Value>>,
    pub reference_image_ids: Cow<'a, [i64]>,
    pub video_library_image_ids: Cow<'a, [i64]>,
    pub shooting_script_identity: Cow<'a, VideoShootingScriptIdentityV1>,
    pub scenes: Cow<'a, [VideoExecutionSceneV3]>,
    pub source_shot_order: Cow<'a, [String]>,
    pub source_complete: bool,
    pub regenerate_existing: bool,
    pub target_narrative_unit_index: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SegmentPlanHostRequest {
    RenderRules,
    Prepare {
        index: usize,
        call: Box<VideoModelCall>,
    },
    Generate {
        index: usize,
        progress_start: u32,
        progress_end: u32,
    },
    Save {
        index: usize,
        artifacts: Value,
    },
    Progress(SegmentPlanProgress),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SegmentPlanProgress {
    pub current: u32,
    pub message: String,
    pub kind: SegmentPlanProgressKind,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SegmentPlanProgressKind {
    Progress,
    Restored {
        item_index: usize,
        item_total: usize,
        draft_text: String,
    },
    Published {
        source_shot_id: String,
        item_position: usize,
        item_total: usize,
        draft_text: String,
    },
}

#[async_trait::async_trait]
pub trait SegmentPlanHost: Send {
    async fn render_rules(&mut self) -> Result<String, AppError>;

    async fn prepare(
        &mut self,
        index: usize,
        call: VideoModelCall,
        validator: &mut dyn VideoModelValidator,
    ) -> Result<Option<String>, AppError>;

    async fn generate(
        &mut self,
        index: usize,
        progress_start: u32,
        progress_end: u32,
        validator: &mut dyn VideoModelValidator,
    ) -> Result<String, AppError>;

    async fn save(
        &mut self,
        index: usize,
        artifacts: Value,
    ) -> Result<Option<PreparedVideoPromptGenerationTrace>, AppError>;

    async fn progress(&mut self, update: SegmentPlanProgress) -> Result<(), AppError>;
}
