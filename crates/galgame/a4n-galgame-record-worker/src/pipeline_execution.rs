use a4n_api_contract::galgame::{GalgamePipelineStopAfter, GalgameScriptDetail};
use a4n_db::workflow::{self, UpsertWorkflowCheckpointInput};
use a4n_domain::{
    collaboration::ProjectAccessRole,
    galgame::GalgamePipelineStartStage as Stage,
    media_authoring::{AdaptationTarget, AuthoringDocumentRef, AuthoringDocumentStatus},
    workflow::{WORKFLOW_STATUS_CANCELLED, WORKFLOW_STATUS_COMPLETED, WORKFLOW_STATUS_RUNNING},
};
use a4n_error::AppError;
use a4n_galgame_core::pipeline::{
    GalgameChapterAdaptation, GalgamePipelinePromptContext, context::load_galgame_prompt_context,
    galgame_adaptation_projection, persist::GalgameScriptPersistPlan,
    prompt::galgame_source_markers,
};
use a4n_galgame_core::script::load_galgame_context;
use a4n_galgame_host_contract::pipeline::{
    CHECKPOINT_ASSET_GENERATION, GALGAME_PIPELINE_WORKFLOW_KIND, GalgameModelStageRequest,
    GalgamePipelineRunRequest, should_restore_galgame_stage_checkpoint,
    validate_galgame_pipeline_stage_range,
};
use serde_json::{Value, json};

use crate::{GalgameRecordWorker, script::PublishGalgameScriptInput};

mod branch;
pub(super) mod stages;

#[async_trait::async_trait]
pub(super) trait PipelineWorkerHost: Send {
    async fn adapt_chapter(&mut self, chapter_id: i64) -> Result<(), AppError>;
    async fn adapt_synced_chapter(
        &mut self,
        chapter_id: i64,
        previous_plan_id: i64,
    ) -> Result<(), AppError>;
    async fn progress(&mut self, stage: Stage, message: &str) -> Result<(), AppError>;
    async fn set_model_context(&mut self, marked_projection: Value) -> Result<(), AppError>;
    async fn model_stage(
        &mut self,
        request: GalgameModelStageRequest,
        validate: &mut (dyn FnMut(Value) -> Result<Value, AppError> + Send),
    ) -> Result<(), AppError>;
}

struct PipelineRun<'a> {
    worker: &'a GalgameRecordWorker,
    request: &'a GalgamePipelineRunRequest,
    host: &'a mut dyn PipelineWorkerHost,
    user_id: i64,
}

impl GalgameRecordWorker {
    pub(super) async fn run_pipeline(
        &self,
        user_id: i64,
        request: &GalgamePipelineRunRequest,
        host: &mut dyn PipelineWorkerHost,
    ) -> Result<Option<GalgameScriptDetail>, AppError> {
        let input = &request.input;
        self.verify_project_access(user_id, input.project_id, ProjectAccessRole::Editor)
            .await?;
        validate_galgame_pipeline_stage_range(input.start_from_stage, input.stop_after)?;
        let mut run = PipelineRun {
            worker: self,
            request,
            host,
            user_id,
        };
        run.check_active().await?;
        let keys = match input.start_from_stage {
            Some(stage) => stage.checkpoint_keys_to_clear(),
            None if !input.resume_from_checkpoint => {
                Stage::AdaptationPlan.checkpoint_keys_to_clear()
            }
            None => &[],
        };
        if !keys.is_empty() {
            workflow::delete_workflow_checkpoints_by_keys(
                self.database.executor(),
                request.workflow_run_id,
                keys,
            )
            .await?;
        }

        if input.start_from_stage == Some(Stage::AssetGeneration) {
            let detail = self
                .read_script(user_id, input.project_id)
                .await?
                .ok_or_else(|| {
                    AppError::NotFound(format!("Galgame 剧本不存在: {}", input.project_id))
                })?;
            run.plan_assets(detail.id).await?;
            return Ok(Some(detail));
        }

        let context = run.prepare_context().await?;
        let markers = galgame_source_markers(&context.chapters)?;
        let scenes = galgame_adaptation_projection(&context)?;
        let scenes_json = serde_json::to_value(&scenes)?;
        run.host
            .progress(Stage::AdaptationPlan, "已从本项目改编计划准备 Galgame 场景")
            .await?;
        run.host
            .set_model_context(markers.encode_input(&scenes_json)?)
            .await?;
        let branch = run
            .branch(&context, &scenes, &scenes_json, &markers)
            .await?;
        if input.stop_after == Some(GalgamePipelineStopAfter::BranchDesign) {
            return Ok(None);
        }
        let plan = run
            .text_stages(&context, &scenes, &scenes_json, &branch, &markers)
            .await?;
        let detail = run.publish(plan, branch.reference).await?;
        if input.stop_after != Some(GalgamePipelineStopAfter::Script) {
            run.plan_assets(detail.id).await?;
        }
        Ok(Some(detail))
    }
}

impl PipelineRun<'_> {
    async fn check_active(&mut self) -> Result<(), AppError> {
        let input = &self.request.input;
        let run = workflow::workflow_run_model_by_id(
            self.worker.database.executor(),
            self.request.workflow_run_id,
        )
        .await?;
        if run.workflow_kind != GALGAME_PIPELINE_WORKFLOW_KIND
            || run.project_id != Some(input.project_id)
            || run.root_project_id != Some(self.request.root_project_id)
            || run.source_snapshot_id != Some(self.request.source_snapshot_id)
        {
            return Err(AppError::Forbidden(
                "Galgame Worker 请求与当前项目工作流不同".into(),
            ));
        }
        if run.status == WORKFLOW_STATUS_CANCELLED {
            return Err(AppError::Cancelled);
        }
        if run.status != WORKFLOW_STATUS_RUNNING
            || run.active_task_id.as_deref() != Some(&input.task_id)
        {
            return Err(AppError::InvalidState {
                current: "galgame_pipeline_task_changed".into(),
                operation: "运行 Galgame 管线".into(),
            });
        }
        Ok(())
    }

    async fn prepare_context(&mut self) -> Result<GalgamePipelinePromptContext, AppError> {
        let stage = Stage::AdaptationPlan;
        let db = self.worker.database.executor();
        let project_id = self.request.input.project_id;
        let family = load_galgame_context(db, project_id).await?;
        if family.root_project.id != self.request.root_project_id
            || family.source_snapshot.id != self.request.source_snapshot_id
        {
            return Err(AppError::InvalidState {
                current: "galgame_pipeline_source_changed".into(),
                operation: "准备 Galgame 改编来源".into(),
            });
        }
        let mut context = load_galgame_prompt_context(db, &family).await?;
        self.host.progress(stage, stage.message()).await?;
        let chapter_ids = context
            .chapters
            .iter()
            .map(|chapter| chapter.source_chapter_id)
            .collect::<Vec<_>>();
        let sources = a4n_db::project::resolve_snapshot_sources(
            db,
            project_id,
            context.root_project_id,
            context.source_snapshot_id,
            &chapter_ids,
        )
        .await?;
        for (chapter, source) in context.chapters.iter().zip(sources) {
            self.check_active().await?;
            let prepared = if let Some(adopted) = a4n_db::media_authoring::adopt_current_adaptation(
                db,
                &source,
                AdaptationTarget::Galgame,
            )
            .await?
            {
                adopted
            } else {
                self.host.adapt_chapter(source.source_chapter_id).await?;
                a4n_db::media_authoring::current_adaptation(db, &source, AdaptationTarget::Galgame)
                    .await?
                    .filter(|prepared| prepared.record.status == AuthoringDocumentStatus::Adopted)
                    .ok_or_else(|| {
                        AppError::NotFound(format!(
                            "章节 {} 的已采用改编计划不存在",
                            source.source_chapter_id
                        ))
                    })?
            };
            context.adaptations.push(GalgameChapterAdaptation {
                source_chapter_id: source.source_chapter_id,
                source_snapshot_chapter_id: chapter.source_snapshot_chapter_id,
                chapter_number: source.chapter_number,
                adaptation_plan_id: prepared.record.id,
                adaptation_plan_revision: prepared.record.revision,
                plan: prepared.plan,
            });
        }
        Ok(context)
    }

    async fn publish(
        &mut self,
        plan: GalgameScriptPersistPlan,
        branch_plan: AuthoringDocumentRef,
    ) -> Result<GalgameScriptDetail, AppError> {
        let stage = Stage::PersistScript;
        self.check_active().await?;
        workflow::mark_workflow_current_step(
            self.worker.database.executor(),
            self.request.workflow_run_id,
            stage.key(),
        )
        .await?;
        self.host.progress(stage, stage.message()).await?;
        let input = &self.request.input;
        let detail = self
            .worker
            .publish_script(
                self.user_id,
                input.project_id,
                PublishGalgameScriptInput {
                    workflow_run_id: self.request.workflow_run_id,
                    source_snapshot_id: self.request.source_snapshot_id,
                    task_id: input.task_id.clone(),
                    branch_plan,
                    resume_completed_publication: should_restore_galgame_stage_checkpoint(
                        input.resume_from_checkpoint,
                        input.start_from_stage,
                        stage.order(),
                    ),
                    plan,
                },
            )
            .await?;
        self.host.progress(stage, "已写入 Galgame 剧本").await?;
        Ok(detail)
    }

    async fn plan_assets(&mut self, script_id: i64) -> Result<(), AppError> {
        let stage = Stage::AssetGeneration;
        let run_id = self.request.workflow_run_id;
        let project_id = self.request.input.project_id;
        self.check_active().await?;
        workflow::mark_workflow_current_step(self.worker.database.executor(), run_id, stage.key())
            .await?;
        self.host.progress(stage, stage.message()).await?;
        let summary = self
            .worker
            .plan_galgame_assets(self.user_id, project_id)
            .await?
            .summary;
        workflow::upsert_workflow_checkpoint(
            &self.worker.database,
            UpsertWorkflowCheckpointInput {
                workflow_run_id: run_id,
                step_key: CHECKPOINT_ASSET_GENERATION.into(),
                step_order: stage.order(),
                status: WORKFLOW_STATUS_COMPLETED.into(),
                input_fingerprint_sha256: None,
                input_fingerprint_json: Some(json!({
                    "project_id": project_id,
                    "source_snapshot_id": self.request.source_snapshot_id,
                    "galgame_script_id": script_id,
                })),
                checkpoint_json: Some(serde_json::to_value(&summary)?),
                artifacts_json: Some(json!({
                    "galgame_script_id": script_id,
                    "generation_spec_count": summary.background_specs
                        + summary.portrait_expression_specs + summary.event_cg_specs,
                })),
                generation_run_ids_json: None,
                error_message: None,
                completed: true,
            },
        )
        .await?;
        self.host
            .progress(stage, "已创建 Galgame 资产生成意图")
            .await
    }
}
