//! Galgame 剧本与资产生成流水线编排。

mod pipeline;

use crate::OrchestratorContext;
use a4n_galgame_host_contract::pipeline::GALGAME_PIPELINE_WORKFLOW_KIND;

mod application;
mod pipeline_ports;

mod preview_application;
mod prompt_request;
mod read_models;
#[cfg(test)]
use a4n_galgame_core::rules;

use pipeline::workflow::galgame_pipeline_workflow_run_input;

pub(crate) use a4n_api_contract::galgame::GalgameScriptDetail;
#[cfg(test)]
use a4n_domain::galgame::GalgameCgImportance;
#[cfg(test)]
use a4n_domain::galgame::GalgameStagePositionV2;
pub(crate) use a4n_domain::galgame::{GALGAME_PIPELINE_TOTAL_STEPS, GalgamePipelineStartStage};
#[cfg(test)]
pub(crate) use a4n_domain::galgame::{
    GalgameLinePresentationDocumentV3, GalgameLinePresentationSchemaVersion,
    GalgameLinePresentationV2, GalgamePipelineBeatRefV4, GalgameVisibleCastMemberV2,
    LINE_TYPE_CHOICE, LINE_TYPE_DIALOGUE, LINE_TYPE_MONOLOGUE, LINE_TYPE_NARRATION,
    SCENE_ENTRY_BRANCH, SCENE_ENTRY_MAIN,
};
#[cfg(test)]
use a4n_galgame_core::pipeline::json::{
    GalgameCharacterStaging, GalgamePipelineBackgroundPlan, GalgamePipelineEventCgPlan,
    GalgamePipelineLineDraft, GalgamePipelineLineStaged, GalgamePipelineSceneLineDraft,
    GalgamePipelineSceneLineStaged, GalgameScriptAdaptation, GalgameVisualPlan,
};
#[cfg(test)]
pub(crate) use a4n_galgame_host_contract::pipeline::{
    GalgameAdaptationSceneRef, GalgamePersistLine,
};
pub(crate) use a4n_galgame_host_contract::pipeline::{
    GalgamePersistScene, GalgameSceneRegenerationPlan, galgame_output_schema,
};
#[cfg(test)]
use read_models::galgame_media_binding_summaries;
#[cfg(test)]
use read_models::{
    galgame_pipeline_prompt_context_from_record, galgame_script_detail_from_read_model,
};
#[cfg(test)]
use rules::{
    validate_and_project_presentation, validate_line_semantics, validate_scene_entry_kind,
};

#[cfg(test)]
mod tests;

#[cfg(test)]
use a4n_domain::galgame::{
    GALGAME_ENTITY_SCENE, GALGAME_TARGET_BACKGROUND, GalgameFacingV2, GalgameStageLayerV2,
};
