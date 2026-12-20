use std::collections::HashMap;

use a4n_api_contract::galgame::{GalgamePipelineStopAfter, PreviewGalgamePipelineInput};
use a4n_db::{DbExecutor, DbHandle, media_authoring as authoring, workflow};
use a4n_domain::{
    collaboration::ProjectAccessRole,
    galgame::GalgamePipelineStartStage as Stage,
    media_authoring::{AdaptationTarget, AuthoringDocumentKind, parse_adaptation},
    workflow::WORKFLOW_STATUS_COMPLETED,
};
use a4n_error::AppError;
use a4n_galgame_core::pipeline::{
    GalgameChapterAdaptation, GalgamePipelinePromptContext,
    branch_plan::galgame_pipeline_branch_plan_candidate,
    context::load_galgame_prompt_context,
    galgame_adaptation_projection,
    json::{
        branch_design_from_value, character_staging_from_value, script_adaptation_from_value,
        visual_plan_from_value,
    },
    prompt::{
        galgame_branch_design_session_user_message, galgame_character_staging_user_message,
        galgame_script_adaptation_session_user_message, galgame_source_markers,
        galgame_visual_planning_session_user_message,
    },
};
use a4n_galgame_core::script::load_galgame_context;
use a4n_galgame_host_contract::pipeline::{
    GALGAME_PIPELINE_WORKFLOW_KIND, GalgameModelStage, GalgamePipelinePreviewPlan,
    GalgamePreviewAdaptation, GalgamePreviewStage, galgame_pipeline_business_key,
    should_restore_galgame_stage_checkpoint, validate_galgame_pipeline_stage_range,
};
use serde_json::Value;

use crate::GalgameRecordWorker;

impl GalgameRecordWorker {
    pub(super) async fn prepare_pipeline_preview(
        &self,
        user_id: i64,
        input: PreviewGalgamePipelineInput,
    ) -> Result<GalgamePipelinePreviewPlan, AppError> {
        self.verify_project_access(user_id, input.project_id, ProjectAccessRole::Editor)
            .await?;
        let last_stage =
            validate_galgame_pipeline_stage_range(input.start_from_stage, input.stop_after)?;
        let db = self.database.executor();
        let family = load_galgame_context(db, input.project_id).await?;
        if input.start_from_stage == Some(Stage::AssetGeneration) {
            a4n_galgame_core::script::find_script_detail(db, &family)
                .await?
                .ok_or_else(|| {
                    AppError::NotFound(format!("Galgame 剧本不存在: {}", input.project_id))
                })?;
            return Ok(GalgamePipelinePreviewPlan::NoModelSteps);
        }

        let mut context = load_galgame_prompt_context(db, &family).await?;
        let chapters = load_branch_adaptations(db, &mut context, false).await?;
        if !chapters.is_empty() {
            return Ok(GalgamePipelinePreviewPlan::MissingAdaptations { chapters });
        }

        let branch = if input.stop_after != Some(GalgamePipelineStopAfter::BranchDesign)
            && input.start_from_stage != Some(Stage::BranchDesign)
        {
            galgame_pipeline_branch_plan_candidate(db, input.project_id, &context, true)
                .await?
                .matching()
                .map(|record| record.document.clone())
        } else {
            None
        };
        let mut outputs =
            preview_checkpoints(&self.database, &input, context.source_snapshot_id, branch).await?;
        let branch = outputs.remove(&Stage::BranchDesign);
        let script = outputs.remove(&Stage::ScriptAdaptation);
        let staging = outputs.remove(&Stage::CharacterStaging);
        let source_markers = galgame_source_markers(&context.chapters)?;
        let eligible = |stage: Stage| {
            stage.order() <= last_stage.order()
                && input
                    .start_from_stage
                    .is_none_or(|start| start.order() <= stage.order())
        };
        let mut steps = Vec::new();
        if eligible(Stage::BranchDesign) && branch.is_none() {
            steps.push(GalgamePreviewStage {
                stage: GalgameModelStage::BranchDesign,
                user_prompt: galgame_branch_design_session_user_message(&source_markers)?,
            });
        }
        if eligible(Stage::ScriptAdaptation)
            && let Some(branch) = branch
        {
            steps.push(GalgamePreviewStage {
                stage: GalgameModelStage::ScriptAdaptation,
                user_prompt: galgame_script_adaptation_session_user_message(
                    &context.chapters,
                    &branch,
                    &source_markers,
                )?,
            });
        }
        if eligible(Stage::CharacterStaging)
            && let Some(script) = script
        {
            steps.push(GalgamePreviewStage {
                stage: GalgameModelStage::CharacterStaging,
                user_prompt: galgame_character_staging_user_message(
                    &script,
                    &context.speaker_profiles,
                    &source_markers,
                )?,
            });
        }
        if eligible(Stage::VisualPlanning)
            && let Some(staging) = staging
        {
            steps.push(GalgamePreviewStage {
                stage: GalgameModelStage::VisualPlanning,
                user_prompt: galgame_visual_planning_session_user_message(
                    &staging,
                    &source_markers,
                )?,
            });
        }
        if steps.is_empty() {
            return Ok(GalgamePipelinePreviewPlan::NoModelSteps);
        }
        let projection = serde_json::to_value(galgame_adaptation_projection(&context)?)?;
        Ok(GalgamePipelinePreviewPlan::ModelStages {
            marked_projection: source_markers.encode_input(&projection)?,
            steps,
        })
    }
}

pub(super) async fn load_branch_adaptations(
    db: &impl DbExecutor,
    context: &mut GalgamePipelinePromptContext,
    require_adopted: bool,
) -> Result<Vec<GalgamePreviewAdaptation>, AppError> {
    let ids = context
        .chapters
        .iter()
        .map(|chapter| chapter.source_chapter_id)
        .collect::<Vec<_>>();
    let sources = a4n_db::project::resolve_snapshot_sources(
        db,
        context.project_id,
        context.root_project_id,
        context.source_snapshot_id,
        &ids,
    )
    .await?;
    let mut missing = Vec::new();
    for ((chapters, sources), ids) in context
        .chapters
        .chunks(authoring::AUTHORING_READ_BATCH_SIZE)
        .zip(sources.chunks(authoring::AUTHORING_READ_BATCH_SIZE))
        .zip(ids.chunks(authoring::AUTHORING_READ_BATCH_SIZE))
    {
        let rows = if require_adopted {
            authoring::adopted_authoring_document_rows_by_source_chapters(
                db,
                context.project_id,
                context.source_snapshot_id,
                AuthoringDocumentKind::AdaptationPlan,
                ids,
            )
            .await?
        } else {
            authoring::current_authoring_document_rows_by_source_chapters(
                db,
                context.project_id,
                context.source_snapshot_id,
                AuthoringDocumentKind::AdaptationPlan,
                ids,
            )
            .await?
        };
        for ((chapter, source), row) in chapters.iter().zip(sources).zip(rows) {
            if let Some(row) = row? {
                let adaptation = parse_adaptation(row.parse()?, source, AdaptationTarget::Galgame)?;
                context.adaptations.push(GalgameChapterAdaptation {
                    source_chapter_id: chapter.source_chapter_id,
                    source_snapshot_chapter_id: chapter.source_snapshot_chapter_id,
                    chapter_number: chapter.chapter_number,
                    adaptation_plan_id: adaptation.record.id,
                    adaptation_plan_revision: adaptation.record.revision,
                    plan: adaptation.plan,
                });
            } else {
                missing.push(GalgamePreviewAdaptation {
                    source_chapter_id: chapter.source_chapter_id,
                    chapter_number: chapter.chapter_number,
                });
            }
        }
    }
    Ok(missing)
}

async fn preview_checkpoints(
    database: &DbHandle,
    input: &PreviewGalgamePipelineInput,
    source_snapshot_id: i64,
    branch: Option<Value>,
) -> Result<HashMap<Stage, Value>, AppError> {
    let mut outputs = HashMap::new();
    if let Some(branch) = branch {
        outputs.insert(Stage::BranchDesign, branch);
    }
    let needs_checkpoint = |stage: Stage| {
        should_restore_galgame_stage_checkpoint(
            input.resume_from_checkpoint,
            input.start_from_stage,
            stage.order(),
        )
    };
    if GalgameModelStage::ALL
        .iter()
        .any(|stage| needs_checkpoint(stage.info().stage))
        && let Some(run) = workflow::latest_workflow_run_by_business_key(
            database.executor(),
            &galgame_pipeline_business_key(input.project_id),
        )
        .await?
        && run.workflow_kind == GALGAME_PIPELINE_WORKFLOW_KIND
        && run.project_id == Some(input.project_id)
        && run.source_snapshot_id == Some(source_snapshot_id)
    {
        for checkpoint in workflow::workflow_checkpoint_summaries(database, run.id).await? {
            let Some(model_stage) = GalgameModelStage::ALL
                .into_iter()
                .find(|stage| stage.info().checkpoint_key == checkpoint.step_key)
            else {
                continue;
            };
            let info = model_stage.info();
            let stage = info.stage;
            let key = info.checkpoint_key;
            if checkpoint.status != WORKFLOW_STATUS_COMPLETED
                || !needs_checkpoint(stage)
                || outputs.contains_key(&stage)
            {
                continue;
            }
            let output = workflow::completed_llm_call_checkpoint_from_fields(
                checkpoint.checkpoint_json.as_ref(),
                checkpoint.artifacts_json.as_ref(),
                key,
            )
            .map_err(|error| invalid_checkpoint(error.to_string()))?
            .parsed_output;
            match model_stage {
                GalgameModelStage::BranchDesign => {
                    branch_design_from_value(output.clone(), key).map(drop)
                }
                GalgameModelStage::ScriptAdaptation => {
                    script_adaptation_from_value(output.clone(), key).map(drop)
                }
                GalgameModelStage::CharacterStaging => {
                    character_staging_from_value(output.clone(), key).map(drop)
                }
                GalgameModelStage::VisualPlanning => {
                    visual_plan_from_value(output.clone(), key).map(drop)
                }
            }?;
            outputs.insert(stage, output);
        }
    }
    if let Some(start) = input.start_from_stage {
        for model_stage in GalgameModelStage::ALL {
            let stage = model_stage.info().stage;
            if stage.order() < start.order() && !outputs.contains_key(&stage) {
                return Err(invalid_checkpoint(format!(
                    "Galgame 请求预览缺少上游 checkpoint: start_from_stage={}, required_stage={}",
                    start.key(),
                    stage.key(),
                )));
            }
        }
    }
    Ok(outputs)
}

fn invalid_checkpoint(operation: String) -> AppError {
    AppError::InvalidState {
        current: "galgame_preview_checkpoint".into(),
        operation,
    }
}
