use a4n_db::media_authoring as records;
use a4n_domain::media_authoring::{
    AdaptationTarget, AuthoringDocumentInputs, AuthoringDocumentKind, AuthoringDocumentStatus,
};
use a4n_domain::source_sync::SourceSyncRunRecord;
use a4n_error::AppError;
use a4n_galgame_host_contract::pipeline::{
    GalgameModelOutputValidator, GalgameModelStage, GalgameModelStageRequest,
    GalgameSceneRegenerationRequest, GalgameSourceSyncHostPort,
};
use a4n_prompt::rendering::PromptRenderer;

use crate::{
    OrchestratorContext,
    media_authoring::{GenerateAdaptation, authoring_source},
    workflow::WorkflowLlmOnceInput,
};

pub(super) struct SourceSyncSceneHost<'a> {
    pub(super) service: &'a OrchestratorContext,
    pub(super) run: &'a SourceSyncRunRecord,
    pub(super) request: GalgameSceneRegenerationRequest,
    pub(super) prompt_renderer: &'a dyn PromptRenderer,
}

#[async_trait::async_trait]
impl GalgameSourceSyncHostPort for SourceSyncSceneHost<'_> {
    async fn prepare_adaptation(
        &self,
        chapter_id: i64,
        previous_plan_id: i64,
    ) -> Result<(), AppError> {
        let db = self.service.database.executor();
        let mut sources = a4n_db::project::resolve_snapshot_sources(
            db,
            self.run.derived_project_id,
            self.run.root_project_id,
            self.run.to_snapshot_id,
            &[chapter_id],
        )
        .await
        .map_err(crate::shooting_script::errors::resolve_source_error)?;
        let target = sources
            .pop()
            .ok_or_else(|| AppError::InvalidArgument("目标章节来源不存在".into()))?;
        let adaptation = match records::current_adaptation(db, &target, AdaptationTarget::Galgame)
            .await?
        {
            Some(prepared) => prepared,
            None => {
                let previous =
                    records::authoring_document(db, self.run.derived_project_id, previous_plan_id)
                        .await?;
                if previous.kind != AuthoringDocumentKind::AdaptationPlan
                    || previous.source_chapter_id != Some(chapter_id)
                    || previous.source_snapshot_id == self.run.to_snapshot_id
                {
                    return Err(AppError::Forbidden("原改编计划与本次场景来源不同".into()));
                }
                self.service.generate_adaptation_plan(GenerateAdaptation {
                    source: &target,
                    target: AdaptationTarget::Galgame,
                    inputs: AuthoringDocumentInputs {
                        dependencies: Vec::new(),
                        sources: vec![authoring_source(&target)?],
                        video_reference: previous.inputs.video_reference,
                        preprocessing_fingerprint: None,
                    },
                    record_id: None,
                    expected_revision: None,
                    previous_plan_id: Some(previous_plan_id),
                    instruction: "依据新的原文更新本章改编计划。保留原有单元与节拍 ID，未受原文变化影响的内容保持原样；明确删除的单元不应伪造替代身份。",
                    workflow_run_id: self.request.workflow_run_id,
                    workflow: "source_sync",
                    source_sync: true,
                    renderer: self.prompt_renderer,
                    stream_reporter: None,
                    cancel_token: None,
                }).await?
            }
        };
        if adaptation.record.status != AuthoringDocumentStatus::Adopted {
            records::adopt_source_sync_adaptation(
                db,
                self.run.derived_project_id,
                adaptation.record.id,
                adaptation.record.revision,
                self.request.workflow_run_id,
            )
            .await?;
        }
        Ok(())
    }

    async fn run_model_stage(
        &self,
        request: GalgameModelStageRequest,
        validator: &dyn GalgameModelOutputValidator,
    ) -> Result<(), AppError> {
        let call_order = match request.stage {
            GalgameModelStage::ScriptAdaptation => 1,
            GalgameModelStage::CharacterStaging => 2,
            GalgameModelStage::VisualPlanning => 3,
            GalgameModelStage::BranchDesign => {
                return Err(AppError::Forbidden("源同步局部重生成不能生成分支".into()));
            }
        };
        let info = request.stage.info();
        let stage_key = info.stage.key();
        self.service
            .run_workflow_llm_once(
                WorkflowLlmOnceInput {
                    stage_key,
                    prompt_renderer: self.prompt_renderer,
                    project_id: self.run.derived_project_id,
                    root_project_id: self.run.root_project_id,
                    workflow_run_id: self.request.workflow_run_id,
                    workflow: "source_sync_regenerate_scene",
                    step_key: format!("source_sync.scene.{}.{stage_key}", self.request.scene_id),
                    call_order,
                    prompt_name: info.prompt_name,
                    prompt_assembly_call_key: "GalgameService.build_source_sync_scene_regeneration",
                    user_prompt: request.user_prompt,
                    cancel_token: None,
                },
                None,
                |value| validator.validate(value),
            )
            .await?;
        Ok(())
    }
}
