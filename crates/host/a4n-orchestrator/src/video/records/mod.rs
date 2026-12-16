use a4n_domain::media::GeneratedVideoRecord;
use a4n_domain::video_prompt::ChapterVideoPromptRecord;
use a4n_error::AppError;
use std::collections::HashSet;

use a4n_domain::source_spans::metadata_source_content_sha256;
use a4n_domain::{
    CanvasFrameKind, EXTERNAL_IMPORT_MODEL,
    image::{
        IMAGE_GENERATION_SOURCE_VIDEO_TAIL_FRAME_CAPTURE, IMAGE_TYPE_CANVAS_FRAME,
        IMAGE_TYPE_VIDEO_TAIL_FRAME,
    },
    source_text_hash,
    video_workflow::{
        WORKFLOW_MODE_CANVAS_ASSEMBLY, WORKFLOW_MODE_CANVAS_TRIM, WORKFLOW_MODE_CANVAS_VIDEO,
        is_assembly_video_workflow_mode, is_generated_video_workflow_mode,
    },
};
use a4n_video::{
    assembly_media_properties, canvas_frame_timestamp, imported_chapter_video_metadata,
    trimmed_video_metadata, validate_video_trim_range,
};
use a4n_video_host_contract::{ImportedVideoRecordFacts, VideoProviderHostPort};
use chrono::Utc;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

pub(crate) use a4n_api_contract::video::generated_video_summary;
use a4n_api_contract::{
    image::GeneratedImageSummary,
    video::{
        AssemblyVideoImportApplicationPort, CanvasAssemblyPlan, CanvasFramePlan,
        CanvasVideoImportApplicationPort, ChapterVideoImportApplicationPort,
        ChapterVideoPromptSummary, CompleteVideoRecordInput, GeneratedVideoSummary,
        VideoCanvasMediaApplicationPort, VideoImportRecordSummary,
        VideoProviderExecutionApplicationPort, VideoRecordCompletion,
        VideoRecordCompletionApplicationPort, VideoRecordCompletionError, VideoRecordDeleteResult,
        VideoRecordFailureApplicationPort, VideoRecordLifecycleApplicationPort,
        VideoTailFrameApplicationPort, VideoTailFrameInput, VideoTailFrameSummary,
        VideoTrimApplicationPort, VideoTrimPlan,
    },
};

use super::{is_canvas_video_record, video_shot_number};

#[derive(Debug, Clone)]
pub(crate) struct PreparedImportedChapterVideoRecord {
    pub video: GeneratedVideoRecord,
    pub prompt: ChapterVideoPromptRecord,
}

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

fn video_import_record_summary(
    video: &GeneratedVideoRecord,
    prompt_id: Option<i64>,
) -> VideoImportRecordSummary {
    VideoImportRecordSummary {
        id: video.id,
        project_id: video.project_id,
        chapter_id: video.chapter_id,
        video_type: video.video_type.clone(),
        workflow_mode: video.workflow_mode.clone(),
        prompt_id,
    }
}

mod imports;
mod lifecycle;
mod ports;

pub(super) use helpers::*;
mod helpers;

#[cfg(test)]
mod tests;
