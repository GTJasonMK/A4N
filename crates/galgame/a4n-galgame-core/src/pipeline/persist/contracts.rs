pub(super) use crate::pipeline::GalgamePipelineSourceSpan;
use crate::pipeline::json::{GalgamePipelineBranchSceneLineStaged, GalgamePipelineScene};
pub use a4n_galgame_host_contract::pipeline::{
    GalgameAdaptationSceneRef, GalgamePersistChoice, GalgamePersistLine, GalgamePersistScene,
    GalgameScriptPersistPlan,
};

pub(super) struct GalgameBranchSceneContext<'a> {
    pub(super) scenes: &'a [GalgamePipelineScene],
    pub(super) source_snapshot_chapter_id: i64,
    pub(super) adaptation_source: GalgameAdaptationSceneRef,
    pub(super) location: Option<String>,
    pub(super) time_of_day: Option<String>,
    pub(super) source_scene_summary: Option<String>,
    pub(super) branch_lines_by_id:
        &'a std::collections::BTreeMap<&'a str, &'a GalgamePipelineBranchSceneLineStaged>,
    pub(super) source_span_by_id:
        &'a std::collections::BTreeMap<&'a str, &'a GalgamePipelineSourceSpan>,
}
