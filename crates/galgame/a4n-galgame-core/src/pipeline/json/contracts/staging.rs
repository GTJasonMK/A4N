pub use a4n_domain::galgame::GalgameLinePresentationV2;
use serde::{Deserialize, Serialize};

use super::scene_script::GalgamePipelineBeatRefV4;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GalgameCharacterStaging {
    pub scene_lines: Vec<GalgamePipelineSceneLineStaged>,
    pub branch_scene_lines: Vec<GalgamePipelineBranchSceneLineStaged>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GalgamePipelineSceneLineStaged {
    pub scene_index: i32,
    pub lines: Vec<GalgamePipelineLineStaged>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GalgamePipelineLineStaged {
    pub index: i32,
    pub origin: a4n_domain::media_authoring::AdaptationOrigin,
    pub beat_ref: GalgamePipelineBeatRefV4,
    pub line_type: String,
    pub speaker_profile_id: Option<i64>,
    pub speaker_name: Option<String>,
    pub text: String,
    pub presentation: GalgameLinePresentationV2,
    pub source_span_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GalgamePipelineBranchSceneLineStaged {
    pub branch_id: String,
    pub lines: Vec<GalgamePipelineLineStaged>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub(in crate::pipeline::json) struct CharacterStagingRaw {
    pub(in crate::pipeline::json) scene_lines: Vec<SceneLineStagedRaw>,
    pub(in crate::pipeline::json) branch_scene_lines: Vec<BranchSceneLineStagedRaw>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub(in crate::pipeline::json) struct SceneLineStagedRaw {
    pub(in crate::pipeline::json) scene_index: i32,
    pub(in crate::pipeline::json) lines: Vec<LineStagedRaw>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub(in crate::pipeline::json) struct LineStagedRaw {
    pub(in crate::pipeline::json) index: i32,
    pub(in crate::pipeline::json) origin: a4n_domain::media_authoring::AdaptationOrigin,
    pub(in crate::pipeline::json) beat_ref: GalgamePipelineBeatRefV4,
    pub(in crate::pipeline::json) line_type: String,
    pub(in crate::pipeline::json) speaker_profile_id: Option<i64>,
    pub(in crate::pipeline::json) speaker_name: Option<String>,
    pub(in crate::pipeline::json) text: String,
    pub(in crate::pipeline::json) presentation: GalgameLinePresentationV2,
    pub(in crate::pipeline::json) source_span_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub(in crate::pipeline::json) struct BranchSceneLineStagedRaw {
    pub(in crate::pipeline::json) branch_id: String,
    pub(in crate::pipeline::json) lines: Vec<LineStagedRaw>,
}
