mod branch;
mod contracts;
mod lines;
mod rules;
mod scene_script;
mod staging;
mod visual;

#[cfg(test)]
use crate::rules::validate_staged_presentation;
pub use branch::branch_design_from_value;
#[cfg(test)]
use contracts::GalgameLinePresentationV2;
pub use contracts::{
    GalgameAdaptationProjection, GalgameBranchDesign, GalgameCharacterStaging,
    GalgamePipelineBackgroundPlan, GalgamePipelineBranchSceneLineStaged, GalgamePipelineChoicePlan,
    GalgamePipelineEventCgPlan, GalgamePipelineLineDraft, GalgamePipelineLineStaged,
    GalgamePipelineScene, GalgameScriptAdaptation, GalgameVisualPlan,
};
pub use contracts::{GalgamePipelineSceneLineDraft, GalgamePipelineSceneLineStaged};
pub use scene_script::{adaptation_projection_from_value, script_adaptation_from_value};
pub use staging::character_staging_from_value;
pub use visual::visual_plan_from_value;

#[cfg(test)]
#[test]
fn model_contract_matrix() {
    use a4n_domain::json_contract::typed_output_schema;
    use a4n_galgame_host_contract::pipeline::{GalgameModelStage, galgame_output_schema};

    for stage in GalgameModelStage::ALL {
        let schema = match stage {
            GalgameModelStage::BranchDesign => typed_output_schema::<contracts::BranchDesignRaw>(),
            GalgameModelStage::ScriptAdaptation => {
                typed_output_schema::<contracts::ScriptAdaptationRaw>()
            }
            GalgameModelStage::CharacterStaging => {
                typed_output_schema::<contracts::CharacterStagingRaw>()
            }
            GalgameModelStage::VisualPlanning => typed_output_schema::<contracts::VisualPlanRaw>(),
        };
        let name = stage.info().prompt_name;
        a4n_test_support::model_contract::emit_schema(name, schema.clone());
        assert_eq!(galgame_output_schema(name).unwrap(), schema, "{name}");
    }
}

#[cfg(test)]
mod tests;
