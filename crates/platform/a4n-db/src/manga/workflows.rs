use a4n_db_models::models::generation::{workflow_checkpoint, workflow_run};
use a4n_domain::manga::{MangaPipelineArtifactStage, manga_deleted_checkpoint_keys};
use a4n_error::AppError;
use chrono::Utc;
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
    sea_query::Expr,
};

use super::{MangaPromptRecordError, manga_record_database};

pub async fn resumable_manga_workflow(
    db: &impl crate::DbExecutor,
    project_id: i64,
    chapter_id: i64,
    input_fingerprint: &serde_json::Value,
) -> Result<a4n_domain::workflow::WorkflowRunSummary, AppError> {
    let business_key = a4n_domain::manga::manga_pipeline_business_key(project_id, chapter_id);
    use crate::workflow::{
        self, ListWorkflowRunsInput, WORKFLOW_STATUS_CANCELLED, WORKFLOW_STATUS_COMPLETED,
        WORKFLOW_STATUS_FAILED, WORKFLOW_STATUS_INTERRUPTED,
    };
    let runs = workflow::list_workflow_runs(
        db,
        ListWorkflowRunsInput {
            project_id: Some(project_id),
            chapter_id: Some(chapter_id),
            chapter_ids: None,
            workflow_kind: Some("manga_pipeline".to_string()),
            status: None,
            resumable_only: Some(true),
            limit: Some(100),
        },
    )
    .await?;
    let candidates = runs
        .into_iter()
        .filter(|run| {
            matches!(
                run.status.as_str(),
                WORKFLOW_STATUS_FAILED | WORKFLOW_STATUS_CANCELLED | WORKFLOW_STATUS_INTERRUPTED
            ) && run.business_key == business_key
                && run.input_fingerprint_json.as_ref() == Some(input_fingerprint)
        })
        .collect::<Vec<_>>();
    let checkpoint_rows = workflow::workflow_checkpoint_statuses_for_runs(
        db,
        &candidates.iter().map(|run| run.id).collect::<Vec<_>>(),
    )
    .await?;
    let mut completed_checkpoint_counts = std::collections::HashMap::<i64, usize>::new();
    for (workflow_run_id, status) in checkpoint_rows {
        if status == WORKFLOW_STATUS_COMPLETED {
            *completed_checkpoint_counts
                .entry(workflow_run_id)
                .or_default() += 1;
        }
    }
    let mut selected = None;
    for run in candidates {
        let completed_checkpoint_count = completed_checkpoint_counts
            .get(&run.id)
            .copied()
            .unwrap_or_default();
        if completed_checkpoint_count == 0 {
            continue;
        }
        if selected
            .as_ref()
            .is_none_or(|(_, best_count)| completed_checkpoint_count > *best_count)
        {
            selected = Some((run, completed_checkpoint_count));
        }
    }
    selected
        .map(|(run, _)| run)
        .ok_or_else(|| AppError::InvalidState {
            current: "missing_resumable_manga_workflow".to_string(),
            operation: "续跑漫画流水线".to_string(),
        })
}

pub async fn lock_generated_manga_artifact_write(
    db: &impl crate::DbTransactionExecutor,
    project_id: i64,
    chapter_id: i64,
    workflow_run_id: i64,
    task_id: &str,
) -> Result<Option<serde_json::Value>, AppError> {
    use crate::workflow::{self, WORKFLOW_STATUS_CANCELLED, WORKFLOW_STATUS_RUNNING};

    crate::generation::require_project_owner_lifecycle_active_for_update(db, project_id)
        .await
        .map_err(|error| AppError::InvalidState {
            current: error.to_string(),
            operation: "保存漫画页面产物".into(),
        })?;
    let key = a4n_domain::manga::manga_pipeline_business_key(project_id, chapter_id);
    let run = workflow::latest_workflow_run_by_business_key_for_update(db, &key)
        .await?
        .filter(|run| {
            run.id == workflow_run_id
                && run.workflow_kind == "manga_pipeline"
                && run.project_id == Some(project_id)
                && run.chapter_id == Some(chapter_id)
                && run.active_task_id.as_deref() == Some(task_id)
        })
        .ok_or_else(|| AppError::InvalidState {
            current: "manga_pipeline_task_mismatch".into(),
            operation: "保存漫画页面产物".into(),
        })?;
    if run.status == WORKFLOW_STATUS_CANCELLED {
        return Err(AppError::Cancelled);
    }
    if run.status != WORKFLOW_STATUS_RUNNING {
        return Err(AppError::InvalidState {
            current: run.status,
            operation: "保存漫画页面产物".into(),
        });
    }
    super::artifacts::lock_manga_pipeline_artifact_chapter(db, project_id, chapter_id).await?;
    Ok(run.input_fingerprint_json)
}

pub async fn lock_manual_manga_artifact_write(
    db: &impl crate::DbTransactionExecutor,
    project_id: i64,
    chapter_id: i64,
) -> Result<(), MangaPromptRecordError> {
    lock_manga_manual_write_scope(db, project_id, chapter_id).await?;
    super::artifacts::lock_manga_pipeline_artifact_chapter(db, project_id, chapter_id).await
}

pub(crate) async fn lock_manga_manual_write_scope<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    chapter_id: i64,
) -> Result<Vec<i64>, MangaPromptRecordError> {
    crate::generation::require_project_owner_lifecycle_active_for_update(db, project_id)
        .await
        .map_err(|error| MangaPromptRecordError::InvalidArgument(error.to_string()))?;
    let runs = workflow_run::Entity::find()
        .filter(workflow_run::Column::ProjectId.eq(project_id))
        .filter(workflow_run::Column::ChapterId.eq(chapter_id))
        .filter(
            Condition::any()
                .add(workflow_run::Column::WorkflowKind.eq("manga_pipeline"))
                .add(
                    Condition::all()
                        .add(workflow_run::Column::WorkflowKind.eq("image_generation"))
                        .add(workflow_run::Column::Mode.eq("manga_page")),
                ),
        )
        .order_by_asc(workflow_run::Column::Id)
        .lock_exclusive()
        .all(db)
        .await
        .map_err(manga_record_database("锁定漫画工作流失败"))?;
    if runs
        .iter()
        .any(|run| run.status == crate::workflow::WORKFLOW_STATUS_RUNNING)
    {
        return Err(MangaPromptRecordError::InvalidArgument(
            "漫画流水线正在运行，不能修改或删除产物".into(),
        ));
    }
    Ok(runs.into_iter().map(|run| run.id).collect())
}

pub(crate) async fn invalidate_deleted_manga_checkpoints<C: ConnectionTrait>(
    db: &C,
    run_ids: &[i64],
    chapter_id: i64,
    scope: Option<(MangaPipelineArtifactStage, Option<u32>)>,
) -> Result<(), MangaPromptRecordError> {
    if run_ids.is_empty() {
        return Ok(());
    }
    let mut deletion = workflow_checkpoint::Entity::delete_many()
        .filter(workflow_checkpoint::Column::WorkflowRunId.is_in(run_ids.iter().copied()));
    if let Some((stage, page)) = scope {
        let keys = manga_deleted_checkpoint_keys(chapter_id, stage, page);
        let deletes_image = stage == MangaPipelineArtifactStage::Image
            || MangaPipelineArtifactStage::Image.depends_on(stage);
        let checkpoints = workflow_checkpoint::Entity::find()
            .filter(workflow_checkpoint::Column::WorkflowRunId.is_in(run_ids.iter().copied()))
            .all(db)
            .await
            .map_err(manga_record_database("读取漫画续跑检查点范围失败"))?;
        let ids = checkpoints
            .into_iter()
            .filter(|checkpoint| {
                keys.contains(&checkpoint.step_key)
                    || (deletes_image
                        && checkpoint
                            .input_fingerprint_json
                            .as_ref()
                            .is_some_and(|input| {
                                input["image_type"].as_str() == Some("manga_page")
                                    && input["chapter_id"].as_i64() == Some(chapter_id)
                                    && page.is_none_or(|page| {
                                        input["panel_id"].as_str()
                                            == Some(format!("page{page}").as_str())
                                    })
                            }))
            })
            .map(|checkpoint| checkpoint.id)
            .collect::<Vec<_>>();
        deletion = deletion.filter(workflow_checkpoint::Column::Id.is_in(ids));
    }
    deletion
        .exec(db)
        .await
        .map_err(manga_record_database("清理漫画续跑检查点失败"))?;
    let remaining = workflow_checkpoint::Entity::find()
        .select_only()
        .column(workflow_checkpoint::Column::WorkflowRunId)
        .filter(workflow_checkpoint::Column::WorkflowRunId.is_in(run_ids.iter().copied()))
        .filter(workflow_checkpoint::Column::Status.eq(crate::workflow::WORKFLOW_STATUS_COMPLETED))
        .distinct()
        .into_tuple::<i64>()
        .all(db)
        .await
        .map_err(manga_record_database("读取剩余漫画检查点失败"))?;
    let exhausted = run_ids
        .iter()
        .copied()
        .filter(|id| !remaining.contains(id))
        .collect::<Vec<_>>();
    if !exhausted.is_empty() {
        workflow_run::Entity::update_many()
            .col_expr(workflow_run::Column::CanResume, Expr::value(false))
            .col_expr(
                workflow_run::Column::ResumeBlockReason,
                Expr::value("漫画产物已删除，已无可复用检查点，请重新生成"),
            )
            .col_expr(
                workflow_run::Column::UpdatedAt,
                Expr::value(Utc::now().naive_utc()),
            )
            .filter(workflow_run::Column::Id.is_in(exhausted))
            .filter(workflow_run::Column::CanResume.eq(true))
            .exec(db)
            .await
            .map_err(manga_record_database("更新漫画续跑状态失败"))?;
    }
    Ok(())
}
