mod payload;
mod preparation;

#[cfg(test)]
pub(super) use a4n_galgame_core::pipeline::source_sync::validate_galgame_scene_regeneration_plan_for_apply;
pub(super) use payload::parse_decision_payload;
#[cfg(test)]
pub(super) use preparation::require_galgame_scene_regeneration_plan;
pub(super) use preparation::{
    PreparedSourceSyncDecisionContext, prepare_decision_execution_context,
    prepared_galgame_scene_regeneration_decision,
};
