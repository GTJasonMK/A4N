use a4n_domain::media::GeneratedVideoRecord;
use a4n_media_contract::VideoProbeProperties;
use a4n_video_host_contract::ImportedVideoProperties;
use a4n_video_sidecar_contract::VideoGenerationInput;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;

use crate::CanvasNodeTarget;
use crate::editing_node::CanvasEditingNodeInput;
use crate::result_node::PreparedCanvasResultNode;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateImportedCanvasVideoInput<'a> {
    pub project_id: i64,
    pub properties: ImportedVideoProperties,
    pub source_file_name: Cow<'a, str>,
    pub source_extension: Cow<'a, str>,
    pub imported_at: Cow<'a, str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CanvasNodePreparation {
    Preview,
    GenerateImage,
    GenerateVideo,
    Edit,
    ResolveResult,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepareCanvasNodeInput {
    pub target: CanvasNodeTarget,
    pub workflow_run_id: Option<i64>,
    pub expected_graph_version: Option<i32>,
    pub preparation: CanvasNodePreparation,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedCanvasNode {
    pub graph_version: i32,
    pub input: PreparedCanvasNodeInput,
}

pub const CANVAS_IMAGE_GENERATION_COMMAND: &str = "generate_canvas_image";

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum CanvasMediaArtifactAction {
    Begin,
    Publish { generated_id: i64 },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyCanvasMediaArtifactInput {
    pub target: CanvasNodeTarget,
    pub workflow_run_id: i64,
    pub graph_version: i32,
    pub action: CanvasMediaArtifactAction,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisterCanvasVideoGenerationInput {
    pub target: CanvasNodeTarget,
    pub workflow_run_id: i64,
    pub graph_version: i32,
    pub config_id: i64,
    pub provider_backend: String,
    pub request: VideoGenerationInput,
    pub runtime_config_snapshot: Option<Value>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishCanvasVideoFileInput {
    pub target: CanvasNodeTarget,
    pub workflow_run_id: i64,
    pub graph_version: i32,
    pub video_id: i64,
    pub staging_path: String,
    pub expected_file_size: i64,
    pub probe: VideoProbeProperties,
    pub provider_metadata: Value,
}

pub fn canvas_video_staging_prefix(video_id: i64) -> String {
    format!(".canvas_video_{video_id}_")
}

pub fn canvas_video_publication_cleanup_key(final_path: &str) -> String {
    format!("canvas-video-publication:{final_path}")
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PreparedCanvasNodeInput {
    Image(CanvasImageNodeInput),
    Video {
        input: CanvasVideoNodeInput,
        resume_video: Option<Box<GeneratedVideoRecord>>,
    },
    LlmText,
    Editing(CanvasEditingNodeInput),
    Result(PreparedCanvasResultNode),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisterCanvasImportedMediaInput {
    pub project_id: i64,
    pub record: CanvasImportedMediaRecord,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CanvasImportedMediaRecord {
    Image(i64),
    Video(i64),
    Audio(PreparedCanvasAudio),
}

pub const CANVAS_AUDIO_STAGING_PREFIX: &str = ".canvas_audio_";

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedCanvasAudio {
    pub staging_path: String,
    pub file_name: String,
    pub mime_type: String,
    pub duration_secs: f32,
}

#[derive(Debug)]
pub enum CanvasMediaRegistrationError {
    Rejected(a4n_error::AppError),
    OutcomeUnknown(a4n_error::AppError),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanvasImageNodeInput {
    pub prompt: String,
    pub config_id: Option<i64>,
    pub width: i32,
    pub height: i32,
    pub canvas_text_asset_id: Option<i64>,
    pub source_node_ids: Vec<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanvasVideoNodeInput {
    pub prompt: String,
    pub negative_prompt: Option<String>,
    pub config_id: Option<i64>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub duration_secs: Option<i32>,
    pub fps: Option<i32>,
    pub first_frame_image_id: Option<i64>,
    pub last_frame_image_id: Option<i64>,
    pub reference_image_ids: Vec<i64>,
    pub source_node_ids: Vec<i64>,
    pub canvas_text_asset_id: Option<i64>,
}
