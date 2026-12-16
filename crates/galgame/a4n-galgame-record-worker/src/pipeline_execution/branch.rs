use a4n_api_contract::galgame::GalgamePipelineStopAfter;
use a4n_db::media_authoring as authoring;
use a4n_domain::{
    galgame::GalgamePipelineStartStage as Stage,
    media_authoring::{AuthoringDocumentKind, AuthoringDocumentRef, AuthoringDocumentStatus},
    source_markers::SourceMarkerMap,
};
use a4n_error::AppError;
use a4n_galgame_core::pipeline::{
    GalgamePipelinePromptContext,
    branch_plan::galgame_pipeline_branch_plan_candidate,
    json::{GalgameAdaptationProjection, GalgameBranchDesign, branch_design_from_value},
    persist::validate_galgame_branch_design,
    prompt::{galgame_branch_design_session_user_message, galgame_branch_design_user_message},
};
use a4n_galgame_host_contract::pipeline::{GalgameModelStage, GalgameModelStageRequest};
use serde_json::Value;

use super::PipelineRun;

pub(super) struct BranchStage {
    pub(super) value: Value,
    pub(super) plan: GalgameBranchDesign,
    pub(super) reference: AuthoringDocumentRef,
}

impl PipelineRun<'_> {
    pub(super) async fn branch(
        &mut self,
        context: &GalgamePipelinePromptContext,
        scenes: &GalgameAdaptationProjection,
        projection: &Value,
        markers: &SourceMarkerMap,
    ) -> Result<BranchStage, AppError> {
        self.check_active().await?;
        let stage = Stage::BranchDesign;
        let project_id = self.request.input.project_id;
        let db = self.worker.database.executor();
        let candidate =
            galgame_pipeline_branch_plan_candidate(db, project_id, context, false).await?;
        let review = self.request.input.stop_after == Some(GalgamePipelineStopAfter::BranchDesign);
        if !review
            && self.request.input.start_from_stage != Some(stage)
            && let Some(record) = candidate.matching()
        {
            let plan = branch_design_from_value(record.document.clone(), "采用已保存分支计划")?;
            validate_galgame_branch_design(&plan, scenes)?;
            if record.status == AuthoringDocumentStatus::Draft {
                authoring::adopt_authoring_document(db, project_id, record.id, record.revision)
                    .await?;
            }
            return Ok(BranchStage {
                value: record.document.clone(),
                plan,
                reference: record.reference(),
            });
        }

        self.host.progress(stage, stage.message()).await?;
        let model_stage = GalgameModelStage::BranchDesign;
        let (value, plan) = self
            .model(
                GalgameModelStageRequest {
                    stage: model_stage,
                    user_prompt: galgame_branch_design_session_user_message(markers)?,
                    fingerprint_user_prompt: Some(galgame_branch_design_user_message(
                        projection, markers,
                    )?),
                },
                markers,
                |value| {
                    let plan = branch_design_from_value(value, model_stage.info().prompt_name)?;
                    validate_galgame_branch_design(&plan, scenes)?;
                    Ok(plan)
                },
            )
            .await?;
        self.check_active().await?;
        let draft = candidate
            .editable
            .filter(|record| record.status == AuthoringDocumentStatus::Draft);
        let record = authoring::save_authoring_document(
            db,
            authoring::SaveAuthoringDocument {
                project_id,
                source_snapshot_id: context.source_snapshot_id,
                source_chapter_id: None,
                kind: AuthoringDocumentKind::GalgameBranchPlan,
                record_id: draft.as_ref().map(|record| record.id),
                expected_revision: draft.map(|record| record.revision),
                inputs: candidate.inputs,
                document: value.clone(),
            },
        )
        .await?;
        if !review {
            authoring::adopt_authoring_document(db, project_id, record.id, record.revision).await?;
        }
        self.host
            .progress(
                stage,
                if review {
                    "分支计划草稿已保存，可以检查、编辑后采用"
                } else {
                    "已采用 Galgame 分支计划"
                },
            )
            .await?;
        Ok(BranchStage {
            value,
            plan,
            reference: record.reference(),
        })
    }
}
