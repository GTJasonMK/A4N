use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GalgameScriptPersistPlan {
    pub scenes: Vec<GalgamePersistScene>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GalgameAdaptationSceneRef {
    pub plan_id: i64,
    pub plan_revision: i32,
    pub unit_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GalgamePersistScene {
    pub scene_index: i32,
    pub source_snapshot_chapter_id: i64,
    pub adaptation_source: Option<GalgameAdaptationSceneRef>,
    pub title: String,
    pub location: Option<String>,
    pub time_of_day: Option<String>,
    pub participants_json: Value,
    pub background_note: Option<String>,
    pub entry_kind: String,
    pub next_scene_index: Option<i32>,
    pub lines: Vec<GalgamePersistLine>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GalgamePersistLine {
    pub line_index: i32,
    pub line_type: String,
    pub speaker_profile_id: Option<i64>,
    pub text: String,
    pub expression: Option<String>,
    pub pose: Option<String>,
    pub position: Option<String>,
    pub presentation_json: Value,
    pub text_anchor_id: Option<i64>,
    pub choices: Vec<GalgamePersistChoice>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GalgamePersistChoice {
    pub option_index: i32,
    pub option_text: String,
    pub target_scene_index: i32,
}
