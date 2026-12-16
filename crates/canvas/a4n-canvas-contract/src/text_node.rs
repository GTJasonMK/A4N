use a4n_domain::prompt::PromptDefinition;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::CanvasNodeTarget;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CanvasTextNodePreparation {
    Render,
    Model {
        definition: Box<PromptDefinition>,
        preview: bool,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepareCanvasTextNodeInput {
    pub target: CanvasNodeTarget,
    pub workflow_run_id: Option<i64>,
    pub expected_graph_version: Option<i32>,
    pub mode: String,
    pub preparation: CanvasTextNodePreparation,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedCanvasTextNode {
    pub graph_version: i32,
    pub node_config: Value,
    pub input_json: Value,
    pub model: Option<PreparedCanvasTextModel>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedCanvasTextModel {
    pub config_id: Option<i64>,
    pub request: Value,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CanvasTextArtifactAction {
    BeginModel,
    Publish,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyCanvasTextArtifactInput {
    pub target: CanvasNodeTarget,
    pub workflow_run_id: i64,
    pub graph_version: i32,
    pub node_config: Value,
    pub action: CanvasTextArtifactAction,
}
