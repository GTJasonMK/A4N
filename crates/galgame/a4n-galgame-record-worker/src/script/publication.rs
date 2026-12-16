use a4n_api_contract::galgame::GalgameScriptDetail;
use a4n_db::{DbExecutor, TransactionTrait, galgame, workflow};
use a4n_domain::{
    collaboration::ProjectAccessRole,
    galgame::GalgamePipelineStartStage,
    generation::canonical_json_sha256,
    media_authoring::AuthoringDocumentRef,
    workflow::{WORKFLOW_STATUS_CANCELLED, WORKFLOW_STATUS_COMPLETED, WORKFLOW_STATUS_RUNNING},
};
use a4n_error::AppError;
use a4n_galgame_core::{
    errors::galgame_story_graph_record_error,
    pipeline::persist::GalgameScriptPersistPlan,
    script::{find_script_detail, load_galgame_context},
};
use a4n_galgame_host_contract::pipeline::{
    CHECKPOINT_LINES_STAGED, CHECKPOINT_PERSIST_SCRIPT, CHECKPOINT_SCENES, CHECKPOINT_VISUAL_PLAN,
    GALGAME_PIPELINE_WORKFLOW_KIND,
};
use serde_json::{Value, json};

use crate::GalgameRecordWorker;

mod graph;
mod records;
mod validation;

pub(crate) struct PublishGalgameScriptInput {
    pub workflow_run_id: i64,
    pub source_snapshot_id: i64,
    pub task_id: String,
    pub branch_plan: AuthoringDocumentRef,
    pub resume_completed_publication: bool,
    pub plan: GalgameScriptPersistPlan,
}

impl GalgameRecordWorker {
    pub(crate) async fn ensure_regeneration_safe(
        &self,
        user_id: i64,
        project_id: i64,
    ) -> Result<(), AppError> {
        self.verify_project_access(user_id, project_id, ProjectAccessRole::Editor)
            .await?;
        regeneration_graph_revision(self.database.executor(), project_id).await?;
        Ok(())
    }

    pub(crate) async fn publish_script(
        &self,
        user_id: i64,
        project_id: i64,
        input: PublishGalgameScriptInput,
    ) -> Result<GalgameScriptDetail, AppError> {
        let fingerprint = canonical_json_sha256(&(&input.branch_plan, &input.plan))?;
        let tx = self.database.executor().begin().await?;
        a4n_db::collaboration::verify_project_permission(
            &tx,
            project_id,
            user_id,
            ProjectAccessRole::Editor,
        )
        .await?;
        a4n_db::generation::require_project_owner_lifecycle_active_for_update(&tx, project_id)
            .await
            .map_err(workflow::WorkflowWriteError::from)?;
        let context = load_galgame_context(&tx, project_id).await?;
        let run = workflow::locked_workflow_run_by_id(&tx, input.workflow_run_id).await?;
        let stage = GalgamePipelineStartStage::PersistScript;
        if run.workflow_kind != GALGAME_PIPELINE_WORKFLOW_KIND
            || run.project_id != Some(project_id)
            || run.root_project_id != Some(context.root_project.id)
            || run.source_snapshot_id != Some(input.source_snapshot_id)
            || context.source_snapshot.id != input.source_snapshot_id
        {
            return Err(AppError::InvalidState {
                current: "galgame_publication_source_changed".into(),
                operation: "保存 Galgame 剧本".into(),
            });
        }
        if run.status == WORKFLOW_STATUS_CANCELLED {
            return Err(AppError::Cancelled);
        }
        if run.status != WORKFLOW_STATUS_RUNNING
            || run.current_step_key.as_deref() != Some(stage.key())
            || input.task_id.trim().is_empty()
            || run.active_task_id.as_deref() != Some(input.task_id.as_str())
        {
            return Err(AppError::InvalidState {
                current: "galgame_publication_workflow_changed".into(),
                operation: "保存 Galgame 剧本".into(),
            });
        }
        let revision = regeneration_graph_revision(&tx, project_id).await?;
        let checkpoint = workflow::workflow_checkpoint_summary_by_step_in(
            &tx,
            run.id,
            CHECKPOINT_PERSIST_SCRIPT,
        )
        .await?;
        if let Some(checkpoint) = checkpoint.filter(|row| row.status == WORKFLOW_STATUS_COMPLETED) {
            let same_task = checkpoint
                .input_fingerprint_json
                .as_ref()
                .and_then(|value| value.get("task_id"))
                .and_then(Value::as_str)
                == Some(input.task_id.as_str());
            let same_plan =
                checkpoint.input_fingerprint_sha256.as_deref() == Some(fingerprint.as_str());
            if same_task && !same_plan {
                return Err(AppError::InvalidState {
                    current: "galgame_publication_input_changed".into(),
                    operation: "重试保存 Galgame 剧本".into(),
                });
            }
            if same_plan && (same_task || input.resume_completed_publication) {
                let script_id = checkpoint
                    .checkpoint_json
                    .as_ref()
                    .and_then(|value| value.get("script_id"))
                    .and_then(Value::as_i64);
                let detail = find_script_detail(&tx, &context)
                    .await?
                    .filter(|detail| Some(detail.id) == script_id)
                    .ok_or_else(|| AppError::InvalidState {
                        current: "galgame_publication_script_changed".into(),
                        operation: "恢复已保存的 Galgame 剧本".into(),
                    })?;
                tx.commit().await?;
                return Ok(detail);
            }
        }

        validation::validate_plan(&tx, &context, &input.plan).await?;
        let graph = graph::story_graph_from_persist_plan(
            project_id,
            context.root_project.id,
            context.source_snapshot.id,
            revision
                .checked_add(1)
                .ok_or_else(|| AppError::InvalidArgument("节点图 revision 超出范围".into()))?,
            &input.plan,
        )?;
        let branch_choice_count = input
            .plan
            .scenes
            .iter()
            .flat_map(|scene| &scene.lines)
            .filter(|line| !line.choices.is_empty())
            .count();
        let record = records::galgame_script_record_input(
            &context,
            input.plan,
            input.branch_plan,
            revision,
            graph,
        )?;
        let script = galgame::replace_galgame_script_in_transaction(&tx, record)
            .await
            .map_err(super::errors::galgame_script_record_error)?;
        let detail = find_script_detail(&tx, &context)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Galgame 剧本不存在: {project_id}")))?;
        workflow::upsert_workflow_checkpoint_in_transaction(&tx, workflow::UpsertWorkflowCheckpointInput {
            workflow_run_id: run.id,
            step_key: CHECKPOINT_PERSIST_SCRIPT.into(),
            step_order: stage.order(),
            status: WORKFLOW_STATUS_COMPLETED.into(),
            input_fingerprint_sha256: Some(fingerprint),
            input_fingerprint_json: Some(json!({
                "project_id": project_id,
                "source_snapshot_id": input.source_snapshot_id,
                "task_id": input.task_id,
                "scenes_checkpoint": CHECKPOINT_SCENES,
                "lines_staged_checkpoint": CHECKPOINT_LINES_STAGED,
                "visual_plan_checkpoint": CHECKPOINT_VISUAL_PLAN,
            })),
            checkpoint_json: Some(json!({
                "script_id": script.id,
                "scene_count": detail.scenes.len(),
                "line_count": detail.scenes.iter().map(|scene| scene.lines.len()).sum::<usize>(),
                "branch_choice_count": branch_choice_count,
                "branch_design_persisted": branch_choice_count > 0,
            })),
            artifacts_json: Some(json!({"galgame_script_id": script.id})),
            generation_run_ids_json: None,
            error_message: None,
            completed: true,
        }).await?;
        tx.commit().await?;
        Ok(detail)
    }
}

async fn regeneration_graph_revision(
    db: &impl DbExecutor,
    project_id: i64,
) -> Result<i64, AppError> {
    let current = galgame::current_galgame_story_graph(db, project_id)
        .await
        .map_err(galgame_story_graph_record_error)?;
    if current
        .as_ref()
        .is_some_and(|record| record.is_user_edited())
    {
        return Err(AppError::InvalidState {
            current: "story_graph_manual_edits".into(),
            operation: "重新生成会覆盖手工节点修改，请先重置 Galgame 生成数据".into(),
        });
    }
    Ok(current.map_or(0, |record| record.revision))
}
