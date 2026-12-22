use a4n_error::AppError;
use std::collections::HashSet;

use a4n_domain::source_spans::metadata_source_content_sha256;
use a4n_domain::{
    CanvasFrameKind,
    image::{
        IMAGE_GENERATION_SOURCE_VIDEO_TAIL_FRAME_CAPTURE, IMAGE_TYPE_CANVAS_FRAME,
        IMAGE_TYPE_VIDEO_TAIL_FRAME,
    },
    video_workflow::WORKFLOW_MODE_CANVAS_ASSEMBLY,
};
use a4n_video::{assembly_media_properties, canvas_frame_timestamp};
use a4n_video_host_contract::VideoProviderHostPort;
use chrono::Utc;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

pub(crate) use a4n_api_contract::video::generated_video_summary;
use a4n_api_contract::{
    image::GeneratedImageSummary,
    video::{
        CanvasAssemblyPlan, CanvasFramePlan, ChapterVideoPromptSummary, CompleteVideoRecordInput,
        GeneratedVideoSummary, VideoCanvasMediaApplicationPort,
        VideoProviderExecutionApplicationPort, VideoRecordCompletion,
        VideoRecordCompletionApplicationPort, VideoRecordCompletionError, VideoRecordDeleteResult,
        VideoRecordFailureApplicationPort, VideoRecordLifecycleApplicationPort,
        VideoTailFrameApplicationPort, VideoTailFrameInput, VideoTailFrameSummary,
    },
};

use super::video_shot_number;

#[derive(Debug, Clone)]
pub struct VideoGenerationRecordInput {
    pub project_id: i64,
    pub chapter_id: Option<i64>,
    pub video_type: String,
    pub workflow_mode: Option<String>,
    pub prompt: String,
    pub negative_prompt: Option<String>,
    pub model: String,
    pub width: i32,
    pub height: i32,
    pub duration_secs: f32,
    pub fps: i32,
    pub source_video_id: Option<i64>,
    pub source_image_id: Option<i64>,
    pub metadata_json: Option<Value>,
    pub provider_request_snapshot: Value,
    pub provider_backend: String,
    pub step_key: String,
    pub title: String,
    pub prompt_template_name: Option<String>,
    pub prompt_id: Option<i64>,
}

mod imports;
mod lifecycle;
mod ports;

#[cfg(test)]
mod tests;
