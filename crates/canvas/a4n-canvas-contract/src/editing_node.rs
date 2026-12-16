use a4n_domain::CanvasFrameKind;
use serde::{Deserialize, Serialize};

pub fn canvas_editing_step_key(node_id: i64) -> Result<String, String> {
    Ok(format!(
        "{}:media_edit",
        a4n_domain::canvas::canvas_node_step_key(node_id)?
    ))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanvasExtractFrameNodeInput {
    pub video_id: i64,
    pub frame_kind: CanvasFrameKind,
    pub at_secs: Option<f32>,
    pub canvas_text_asset_id: Option<i64>,
    pub source_node_ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanvasTrimVideoNodeInput {
    pub video_id: i64,
    pub start_secs: f32,
    pub end_secs: f32,
    pub canvas_text_asset_id: Option<i64>,
    pub source_node_ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanvasAssembleVideoNodeInput {
    pub video_ids: Vec<i64>,
    pub title: Option<String>,
    pub canvas_text_asset_id: Option<i64>,
    pub source_node_ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CanvasEditingNodeInput {
    ExtractFrame(CanvasExtractFrameNodeInput),
    TrimVideo(CanvasTrimVideoNodeInput),
    AssembleVideo(CanvasAssembleVideoNodeInput),
}
