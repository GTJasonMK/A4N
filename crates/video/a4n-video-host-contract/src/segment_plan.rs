use std::borrow::Cow;

use a4n_domain::video_prompt::PreparedVideoPromptGenerationTrace;
use a4n_error::AppError;
use a4n_video_contract::{
    VIDEO_EXECUTION_CONTRACT_EPOCH, VideoExecutionSceneV3, VideoSegmentExecutionRecipeV1,
    VideoSegmentPlanV2, VideoShootingScriptIdentityV1, video_segment_identities,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::preparation::VideoSegmentPlanShot;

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
    pub shooting_script_identity: Cow<'a, VideoShootingScriptIdentityV1>,
    pub scenes: Vec<SegmentPlanScene<'a>>,
    pub source_span_ids: Vec<String>,
    pub source_shot_order: Cow<'a, [String]>,
    pub source_complete: bool,
    pub load_previous_plan: bool,
    pub reuse_published_shots: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SegmentPlanScene<'a> {
    pub context: Value,
    pub shots: Vec<SegmentPlanShot<'a>>,
}

impl<'a> TryFrom<&'a VideoExecutionSceneV3> for SegmentPlanScene<'a> {
    type Error = serde_json::Error;

    fn try_from(scene: &'a VideoExecutionSceneV3) -> Result<Self, Self::Error> {
        let mut context = serde_json::to_value(scene)?;
        context
            .as_object_mut()
            .expect("scene projection")
            .remove("shots");
        Ok(Self {
            context,
            shots: scene
                .shots
                .iter()
                .map(|shot| SegmentPlanShot {
                    validation: shot.into(),
                    start_state: Cow::Borrowed(&shot.start_state),
                    camera_start_state: Cow::Borrowed(&shot.camera_start_state),
                    transition_in: Cow::Borrowed(&shot.transition_in),
                    end_state: Cow::Borrowed(&shot.end_state),
                    camera_end_state: Cow::Borrowed(&shot.camera_end_state),
                    transition_out: Cow::Borrowed(&shot.transition_out),
                })
                .collect(),
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SegmentPlanShot<'a> {
    pub validation: VideoSegmentPlanShot<'a>,
    pub start_state: Cow<'a, str>,
    pub camera_start_state: Cow<'a, str>,
    pub transition_in: Cow<'a, str>,
    pub end_state: Cow<'a, str>,
    pub camera_end_state: Cow<'a, str>,
    pub transition_out: Cow<'a, str>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SegmentPlanHostRequest<'a> {
    Prepare {
        index: usize,
        source_span_ids: Vec<String>,
        reference_context: Value,
    },
    Generate {
        index: usize,
        progress_start: u32,
        progress_end: u32,
    },
    Save {
        index: usize,
        recipes: Cow<'a, [VideoSegmentExecutionRecipeV1]>,
    },
    Progress(SegmentPlanProgress),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SegmentPlanHostReply {
    Prepared(Option<SegmentPlanShotOutput>),
    Generated(SegmentPlanShotOutput),
    Saved(Option<PreparedVideoPromptGenerationTrace>),
    ProgressAcknowledged,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SegmentPlanShotOutput {
    pub segments: Vec<VideoSegmentPlanV2>,
    pub raw: String,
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
    async fn step(
        &mut self,
        request: SegmentPlanHostRequest<'_>,
    ) -> Result<SegmentPlanHostReply, AppError>;
}
