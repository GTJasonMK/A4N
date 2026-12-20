use a4n_db_models::models::generation::{workflow_checkpoint, workflow_run};
#[cfg(any(feature = "manga-storage", test))]
use a4n_domain::manga::manga_pipeline_business_key;
use a4n_domain::manga::{MangaPipelineArtifactStage, manga_deleted_checkpoint_keys};
#[cfg(any(feature = "manga-storage", test))]
use a4n_error::AppError;
use chrono::Utc;
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
    sea_query::Expr,
};

use super::{MangaPromptRecordError, manga_record_database};

#[cfg(feature = "manga-storage")]
pub async fn begin_manga_pipeline_workflow(
    db: &impl crate::DbExecutor,
    user_id: i64,
    project_id: i64,
    chapter_id: i64,
    fingerprint: serde_json::Value,
    task_id: &str,
    resume: bool,
) -> Result<i64, AppError> {
    use a4n_db_models::models::{generation::generation_task_checkpoint, task::task_queue};
    use a4n_domain::task_queue::TaskKind;

    use crate::workflow::{
        self, UpsertWorkflowRunInput, WORKFLOW_STATUS_INTERRUPTED, WORKFLOW_STATUS_RUNNING,
        WorkflowWriteError,
    };

    let tx = db.begin().await?;
    crate::generation::require_project_lifecycle_active_for_update(&tx, user_id, project_id)
        .await
        .map_err(WorkflowWriteError::from)?;
    // Terminal task writes lock the same checkpoint before reading the queue binding.
    let eligible = generation_task_checkpoint::Entity::find_by_id(task_id.to_owned())
        .filter(generation_task_checkpoint::Column::RequestedByUserId.eq(user_id))
        .filter(generation_task_checkpoint::Column::ProjectId.eq(project_id))
        .filter(generation_task_checkpoint::Column::TaskKind.eq(TaskKind::MangaGeneration.as_str()))
        .filter(generation_task_checkpoint::Column::TargetKind.eq("manga_pipeline"))
        .filter(generation_task_checkpoint::Column::TargetId.eq(format!("chapter:{chapter_id}")))
        .filter(generation_task_checkpoint::Column::Status.eq("running"))
        .select_only()
        .column(generation_task_checkpoint::Column::TaskId)
        .lock_exclusive()
        .into_tuple::<String>()
        .one(&tx)
        .await?;
    if eligible.is_none() {
        return Err(AppError::InvalidState {
            current: "manga_pipeline_task_mismatch".into(),
            operation: "登记漫画流水线".into(),
        });
    }
    let task = task_queue::Entity::find_by_id(task_id.to_owned())
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("漫画任务不存在: {task_id}")))?;
    let business_key = manga_pipeline_business_key(project_id, chapter_id);
    let previous =
        workflow::latest_workflow_run_by_business_key_for_update(&tx, &business_key).await?;
    if let Some(previous) = previous
        .as_ref()
        .filter(|run| run.status == WORKFLOW_STATUS_RUNNING)
    {
        return if previous.active_task_id.as_deref() == Some(task_id)
            && task.workflow_run_id == Some(previous.id)
            && previous.input_fingerprint_json.as_ref() == Some(&fingerprint)
        {
            tx.commit().await?;
            Ok(previous.id)
        } else {
            Err(AppError::InvalidState {
                current: previous.status.clone(),
                operation: "当前章节已有漫画流水线正在运行".into(),
            })
        };
    }

    let run = if resume {
        workflow::require_workflow_package_admission(&tx, "manga_pipeline").await?;
        let candidate = resumable_manga_workflow(&tx, project_id, chapter_id, &fingerprint).await?;
        let run = workflow::locked_workflow_run_by_id(&tx, candidate.id).await?;
        workflow::resume_locked_workflow_run(&tx, run, Some(task_id), None).await?
    } else {
        let input = UpsertWorkflowRunInput {
            business_key,
            workflow_kind: "manga_pipeline".into(),
            project_id: Some(project_id),
            root_project_id: None,
            source_snapshot_id: None,
            scope_table: Some("chapter".into()),
            scope_id: Some(chapter_id),
            chapter_id: Some(chapter_id),
            mode: None,
            input_fingerprint_json: Some(fingerprint),
            status: WORKFLOW_STATUS_RUNNING.into(),
            current_step_key: None,
            active_task_id: Some(task_id.into()),
            can_resume: true,
            resume_block_reason: None,
            error_message: None,
        };
        if let Some(previous) = previous.filter(|run| {
            run.workflow_kind == "manga_pipeline"
                && run.status == WORKFLOW_STATUS_INTERRUPTED
                && run.input_fingerprint_json == input.input_fingerprint_json
        }) {
            workflow::restart_interrupted_workflow_run(&tx, previous.id, input).await?
        } else {
            workflow::upsert_workflow_run_in_transaction(&tx, input).await?
        }
    };
    crate::queue::bind_locked_task_queue_row_to_workflow(&tx, task, run.id)
        .await
        .map_err(|error| match error {
            crate::queue::TaskWorkflowBindingError::Conflict { current } => {
                AppError::InvalidState {
                    current: format!("task_queue.workflow_run_id={current}"),
                    operation: "登记漫画流水线".into(),
                }
            }
            crate::queue::TaskWorkflowBindingError::Database(error) => AppError::database(error),
        })?;
    tx.commit().await?;
    Ok(run.id)
}

#[cfg(any(feature = "manga-storage", test))]
pub async fn resumable_manga_workflow(
    db: &impl crate::DbExecutor,
    project_id: i64,
    chapter_id: i64,
    input_fingerprint: &serde_json::Value,
) -> Result<a4n_domain::workflow::WorkflowRunSummary, AppError> {
    let business_key = manga_pipeline_business_key(project_id, chapter_id);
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

#[cfg(any(feature = "manga-storage", test))]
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

#[cfg(any(feature = "manga-storage", test))]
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
