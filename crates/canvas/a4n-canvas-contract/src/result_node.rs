use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::CanvasNodeTarget;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyCanvasResultNodeInput {
    pub target: CanvasNodeTarget,
    pub graph_version: i32,
    pub workflow_run_id: i64,
    pub value: CanvasResultNodeValue,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedCanvasResultNode {
    pub input_fingerprint_json: Value,
    pub value: CanvasResultNodeValue,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanvasResultNodeValue {
    pub text: Option<String>,
    pub generated_image_id: Option<i64>,
    pub generated_video_id: Option<i64>,
    pub media_asset_id: Option<i64>,
    pub source_node_ids: Vec<i64>,
}
