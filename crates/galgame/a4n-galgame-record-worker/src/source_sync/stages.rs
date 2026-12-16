use a4n_domain::source_markers::SourceMarkerMap;
use a4n_error::AppError;
use a4n_galgame_core::pipeline::{
    GalgamePipelinePromptContext,
    json::{
        GalgameAdaptationProjection, GalgameBranchDesign, character_staging_from_value,
        script_adaptation_from_value, visual_plan_from_value,
    },
    persist::{
        build_galgame_script_persist_plan, validate_galgame_script_adaptation,
        validate_galgame_staging,
    },
    prompt::{
        galgame_character_staging_user_message, galgame_script_adaptation_user_message,
        galgame_visual_planning_user_message,
    },
    source_sync::{
        ensure_single_regenerated_scene_lines, ensure_single_regenerated_staged_lines,
        ensure_single_regenerated_visual_plan,
    },
};
use a4n_galgame_host_contract::pipeline::{
    GalgameModelStage, GalgameModelStageRequest, GalgameSceneRegenerationPlan,
};
use serde_json::json;

use crate::pipeline_execution::{
    PipelineWorkerHost,
    stages::{ValidatedVisualPlan, validate_model_stage},
};

pub(super) async fn regenerate_scene_stages(
    host: &mut dyn PipelineWorkerHost,
    context: &GalgamePipelinePromptContext,
    projection: &GalgameAdaptationProjection,
    branch: &GalgameBranchDesign,
    markers: &SourceMarkerMap,
) -> Result<GalgameSceneRegenerationPlan, AppError> {
    let projection_json = serde_json::to_value(projection)?;
    let branch_json = serde_json::to_value(branch)?;
    let stage = GalgameModelStage::ScriptAdaptation;
    let (script_json, script) = validate_model_stage(
        host,
        GalgameModelStageRequest {
            stage,
            user_prompt: galgame_script_adaptation_user_message(
                &context.chapters,
                &projection_json,
                &branch_json,
                markers,
            )?,
            fingerprint_user_prompt: None,
        },
        markers,
        |value| {
            let parsed = script_adaptation_from_value(value, stage.info().prompt_name)?;
            ensure_single_regenerated_scene_lines(&parsed)?;
            validate_galgame_script_adaptation(&parsed, projection, branch, &context.source_spans)?;
            Ok(parsed)
        },
    )
    .await?;
    let stage = GalgameModelStage::CharacterStaging;
    let (staging_json, staging) = validate_model_stage(
        host,
        GalgameModelStageRequest {
            stage,
            user_prompt: galgame_character_staging_user_message(
                &script_json,
                &context.speaker_profiles,
                markers,
            )?,
            fingerprint_user_prompt: None,
        },
        markers,
        |value| {
            let parsed = character_staging_from_value(value, stage.info().prompt_name)?;
            ensure_single_regenerated_staged_lines(&parsed)?;
            validate_galgame_staging(&parsed, &script, &context.speaker_profiles)?;
            Ok(parsed)
        },
    )
    .await?;
    let stage = GalgameModelStage::VisualPlanning;
    let (visual_json, validated) = validate_model_stage(
        host,
        GalgameModelStageRequest {
            stage,
            user_prompt: galgame_visual_planning_user_message(
                &projection_json,
                &staging_json,
                markers,
            )?,
            fingerprint_user_prompt: None,
        },
        markers,
        |value| {
            let parsed = visual_plan_from_value(value, stage.info().prompt_name)?;
            ensure_single_regenerated_visual_plan(&parsed)?;
            let script = build_galgame_script_persist_plan(
                projection,
                &staging,
                &parsed,
                branch,
                &context.source_spans,
            )?;
            Ok(ValidatedVisualPlan {
                output: parsed,
                script,
            })
        },
    )
    .await?;
    let scene =
        validated
            .script
            .scenes
            .into_iter()
            .next()
            .ok_or_else(|| AppError::InvalidState {
                current: "galgame_source_sync_regeneration_empty_plan".into(),
                operation: "build_source_sync_scene_regeneration".into(),
            })?;
    Ok(GalgameSceneRegenerationPlan {
        scene,
        stage_outputs_json: json!({
            "adaptation_projection": projection_json,
            "script_adaptation": script_json,
            "character_staging": staging_json,
            "visual_planning": visual_json,
            "branch_design": branch_json,
        }),
    })
}
