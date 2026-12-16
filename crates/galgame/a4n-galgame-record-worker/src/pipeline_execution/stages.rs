use a4n_domain::source_markers::SourceMarkerMap;
use a4n_error::AppError;
use a4n_galgame_core::pipeline::{
    GalgamePipelinePromptContext,
    json::{
        GalgameAdaptationProjection, GalgameVisualPlan, character_staging_from_value,
        script_adaptation_from_value, visual_plan_from_value,
    },
    persist::{
        GalgameScriptPersistPlan, build_galgame_script_persist_plan,
        validate_galgame_script_adaptation, validate_galgame_staging,
    },
    prompt::{
        galgame_character_staging_user_message, galgame_script_adaptation_session_user_message,
        galgame_script_adaptation_user_message, galgame_visual_planning_session_user_message,
        galgame_visual_planning_user_message,
    },
};
use a4n_galgame_host_contract::pipeline::{GalgameModelStage, GalgameModelStageRequest};
use serde::Serialize;
use serde_json::Value;

use super::{PipelineRun, PipelineWorkerHost, branch::BranchStage};

#[derive(Serialize)]
pub(crate) struct ValidatedVisualPlan {
    #[serde(flatten)]
    pub(crate) output: GalgameVisualPlan,
    #[serde(skip)]
    pub(crate) script: GalgameScriptPersistPlan,
}

impl PipelineRun<'_> {
    pub(super) async fn text_stages(
        &mut self,
        context: &GalgamePipelinePromptContext,
        scenes: &GalgameAdaptationProjection,
        projection: &Value,
        branch: &BranchStage,
        markers: &SourceMarkerMap,
    ) -> Result<GalgameScriptPersistPlan, AppError> {
        let model_stage = GalgameModelStage::ScriptAdaptation;
        let stage = model_stage.info().stage;
        self.host.progress(stage, stage.message()).await?;
        let (script_json, script) = self
            .model(
                GalgameModelStageRequest {
                    stage: model_stage,
                    user_prompt: galgame_script_adaptation_session_user_message(
                        &context.chapters,
                        &branch.value,
                        markers,
                    )?,
                    fingerprint_user_prompt: Some(galgame_script_adaptation_user_message(
                        &context.chapters,
                        projection,
                        &branch.value,
                        markers,
                    )?),
                },
                markers,
                |value| {
                    let result =
                        script_adaptation_from_value(value, model_stage.info().prompt_name)?;
                    validate_galgame_script_adaptation(
                        &result,
                        scenes,
                        &branch.plan,
                        &context.source_spans,
                    )?;
                    Ok(result)
                },
            )
            .await?;
        self.host
            .progress(stage, "已完成 Galgame 剧本行改编")
            .await?;

        let model_stage = GalgameModelStage::CharacterStaging;
        let stage = model_stage.info().stage;
        self.host.progress(stage, stage.message()).await?;
        let (staging_json, staging) = self
            .model(
                GalgameModelStageRequest {
                    stage: model_stage,
                    user_prompt: galgame_character_staging_user_message(
                        &script_json,
                        &context.speaker_profiles,
                        markers,
                    )?,
                    fingerprint_user_prompt: None,
                },
                markers,
                |value| {
                    let result =
                        character_staging_from_value(value, model_stage.info().prompt_name)?;
                    validate_galgame_staging(&result, &script, &context.speaker_profiles)?;
                    Ok(result)
                },
            )
            .await?;
        self.host
            .progress(stage, "已完成 Galgame 角色演出标注")
            .await?;

        let model_stage = GalgameModelStage::VisualPlanning;
        let stage = model_stage.info().stage;
        self.host.progress(stage, stage.message()).await?;
        let (_, validated) = self
            .model(
                GalgameModelStageRequest {
                    stage: model_stage,
                    user_prompt: galgame_visual_planning_session_user_message(
                        &staging_json,
                        markers,
                    )?,
                    fingerprint_user_prompt: Some(galgame_visual_planning_user_message(
                        projection,
                        &staging_json,
                        markers,
                    )?),
                },
                markers,
                |value| {
                    let output = visual_plan_from_value(value, model_stage.info().prompt_name)?;
                    let script = build_galgame_script_persist_plan(
                        scenes,
                        &staging,
                        &output,
                        &branch.plan,
                        &context.source_spans,
                    )?;
                    Ok(ValidatedVisualPlan { output, script })
                },
            )
            .await?;
        self.host
            .progress(stage, "已完成 Galgame 视觉资产规划")
            .await?;
        Ok(validated.script)
    }

    pub(super) async fn model<T: Serialize + Send>(
        &mut self,
        request: GalgameModelStageRequest,
        markers: &SourceMarkerMap,
        validate: impl Fn(Value) -> Result<T, AppError> + Send + Sync,
    ) -> Result<(Value, T), AppError> {
        self.check_active().await?;
        validate_model_stage(self.host, request, markers, validate).await
    }
}

pub(crate) async fn validate_model_stage<T: Serialize + Send>(
    host: &mut dyn PipelineWorkerHost,
    request: GalgameModelStageRequest,
    markers: &SourceMarkerMap,
    validate: impl Fn(Value) -> Result<T, AppError> + Send + Sync,
) -> Result<(Value, T), AppError> {
    let mut validated = None;
    host.model_stage(request, &mut |value| {
        let typed = validate(markers.decode_output(&value)?)?;
        let canonical = serde_json::to_value(&typed)?;
        validated = Some((canonical.clone(), typed));
        Ok(canonical)
    })
    .await?;
    validated.ok_or_else(|| AppError::ConfigError("Galgame Host 没有确认模型校验结果".into()))
}
