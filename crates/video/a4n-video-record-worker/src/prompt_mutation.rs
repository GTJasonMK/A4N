use a4n_api_contract::{
    video::{
        ChapterVideoPromptSummary, OptimizeChapterVideoPromptInput, UpdateChapterVideoPromptInput,
        VIDEO_PROMPT_DEPENDENCY_VIDEO_DELETION_REASON, VideoPromptDeletionEffects,
        VideoPromptMutation, VideoPromptMutationOutcome, VideoPromptWritePort,
    },
    workflow::WorkflowCancellationResult,
};
use a4n_db::{
    DatabaseTransaction, TransactionTrait, collaboration, generation,
    video::{self, VideoDbError, prompts::consistency, read_models},
    workflow,
};
use a4n_domain::{
    DownstreamConflictStrategy,
    collaboration::ProjectAccessRole,
    video_prompt::{ChapterVideoPromptPatch, ChapterVideoPromptRecord, STATUS_RUNNING},
    video_workflow::VIDEO_STATUS_CANCELLED,
    workflow::{WORKFLOW_STATUS_RUNNING, is_video_status_final_for_cancel_interrupt},
};
use a4n_error::AppError;
use a4n_video_host_contract::prompt_optimization::VideoPromptOptimizationHost;
use a4n_video_record_worker_contract::{VIDEO_PROMPT_MUTATE_OPERATION, VideoPromptMutationInput};
use a4n_worker_contract::{WorkerEnvelope, WorkerFailure, validate_optional_project_scope};
use a4n_worker_db_adapter::map_app_error;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::HeaderMap,
    response::Response,
    routing::post,
};

use crate::{VideoRecordApplication, WorkerState, command_response, validate_request};

pub(super) fn routes() -> Router<WorkerState> {
    Router::new()
        .route("/v1/commands/video.prompt.mutate", post(mutate))
        .layer(DefaultBodyLimit::max(
            a4n_api_contract::video::VIDEO_GENERATION_BODY_LIMIT_BYTES + 4 * 1024,
        ))
}

async fn mutate(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<VideoPromptMutationInput>>,
) -> Response {
    command_response(&state, &headers, request, |request| async {
        validate_request(&request, VIDEO_PROMPT_MUTATE_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        let VideoPromptMutationInput {
            prompt_id,
            mutation,
        } = request.payload;
        VideoRecordApplication::new(state.database.clone())
            .mutate_prompt(user_id, request.project_id, prompt_id, mutation, None)
            .await
            .map_err(map_mutation_error)
    })
    .await
}

fn map_mutation_error(error: AppError) -> WorkerFailure {
    match error {
        AppError::Database(source) => WorkerFailure::internal(format!("数据库错误：{source}")),
        error => map_app_error(error),
    }
}

#[async_trait::async_trait]
impl VideoPromptWritePort for VideoRecordApplication {
    async fn optimize_video_prompt(
        &self,
        user_id: i64,
        prompt_id: i64,
        input: OptimizeChapterVideoPromptInput,
        host: &mut dyn VideoPromptOptimizationHost,
    ) -> Result<VideoPromptMutationOutcome, AppError> {
        self.optimize_video_prompt_with_host(user_id, None, prompt_id, input, host)
            .await
    }

    async fn mutate_video_prompt(
        &self,
        user_id: i64,
        prompt_id: i64,
        mutation: VideoPromptMutation,
    ) -> Result<VideoPromptMutationOutcome, AppError> {
        self.mutate_prompt(user_id, None, prompt_id, mutation, None)
            .await
    }
}

impl VideoRecordApplication {
    pub(super) async fn mutate_prompt(
        &self,
        user_id: i64,
        project_scope: Option<i64>,
        prompt_id: i64,
        mutation: VideoPromptMutation,
        optimization: Option<OptimizationPublication>,
    ) -> Result<VideoPromptMutationOutcome, AppError> {
        let operation = match &mutation {
            VideoPromptMutation::Update { .. } if optimization.is_some() => "优化视频提示词",
            VideoPromptMutation::Update { .. } => "更新视频提示词",
            VideoPromptMutation::Delete { .. } => "删除视频提示词",
        };
        let (tx, prompt) = self
            .begin_prompt_mutation(user_id, project_scope, prompt_id, operation)
            .await?;
        let result =
            apply_prompt_mutation(&tx, user_id, prompt, mutation, optimization, operation).await?;
        tx.commit().await?;
        Ok(result)
    }

    pub(super) async fn prepare_optimization(
        &self,
        user_id: i64,
        project_scope: Option<i64>,
        prompt_id: i64,
        input: &OptimizeChapterVideoPromptInput,
    ) -> Result<OptimizationTarget, AppError> {
        let operation = "优化视频提示词";
        let (tx, prompt) = self
            .begin_prompt_mutation(user_id, project_scope, prompt_id, operation)
            .await?;
        require_prompt_version(&prompt, &input.expected_updated_at)?;
        let plan = plan_mutation(&tx, prompt_id, input.downstream_strategy, operation).await?;
        tx.commit().await?;
        Ok(OptimizationTarget {
            prompt,
            expected_deletion: plan.deletion,
        })
    }

    async fn begin_prompt_mutation(
        &self,
        user_id: i64,
        project_scope: Option<i64>,
        prompt_id: i64,
        operation: &str,
    ) -> Result<(DatabaseTransaction, ChapterVideoPromptRecord), AppError> {
        if prompt_id <= 0 {
            return Err(AppError::InvalidArgument("视频提示词 ID 必须大于 0".into()));
        }
        let db = self.database.connection();
        let (project_id, chapter_id) = video::chapter_video_prompt_scope_by_id(db, prompt_id)
            .await?
            .ok_or_else(|| AppError::NotFound("视频提示词不存在".into()))?;
        validate_optional_project_scope(project_scope, project_id)
            .map_err(|error| AppError::InvalidArgument(error.message().to_owned()))?;
        let tx = db.begin().await?;
        collaboration::verify_project_permission(
            &tx,
            project_id,
            user_id,
            ProjectAccessRole::Editor,
        )
        .await?;
        generation::require_project_lifecycle_active_for_update(&tx, user_id, project_id)
            .await
            .map_err(VideoDbError::from)?;
        consistency::lock_chapter_video_prompt_scope(&tx, chapter_id).await?;
        let prompt = required_prompt(&tx, prompt_id).await?;
        if (prompt.project_id, prompt.chapter_id) != (project_id, chapter_id) {
            return Err(AppError::InvalidArgument(
                "视频提示词归属发生变化，请刷新后重试".into(),
            ));
        }
        if prompt.status == STATUS_RUNNING {
            return Err(AppError::InvalidState {
                current: STATUS_RUNNING.into(),
                operation: operation.into(),
            });
        }
        video::chapter_video_source(&tx, project_id, chapter_id, operation, true).await?;
        Ok((tx, prompt))
    }
}

pub(super) struct OptimizationTarget {
    pub(super) prompt: ChapterVideoPromptRecord,
    pub(super) expected_deletion: Option<VideoPromptDeletionEffects>,
}

pub(super) struct OptimizationPublication {
    pub(super) metadata: serde_json::Value,
    pub(super) generation_run: generation::RecordCompletedGenerationRunWithCheckpointInput,
    pub(super) expected_deletion: Option<VideoPromptDeletionEffects>,
}

struct MutationPlan {
    keep_downstream: bool,
    allow_update: bool,
    deletion: Option<VideoPromptDeletionEffects>,
}

async fn plan_mutation(
    tx: &DatabaseTransaction,
    prompt_id: i64,
    strategy: DownstreamConflictStrategy,
    operation: &str,
) -> Result<MutationPlan, AppError> {
    let dependencies = consistency::prompt_downstream_dependencies(tx, prompt_id).await?;
    let has_downstream = !dependencies.is_empty();
    if has_downstream && strategy == DownstreamConflictStrategy::Reject {
        return Err(AppError::InvalidState {
            current: format!(
                "该视频提示词已有 {} 个下游派生产物",
                dependencies.prompt_ids.len()
                    + dependencies.image_ids.len()
                    + dependencies.video_ids.len()
            ),
            operation: format!("{operation}；请选择删除下游后继续，或保留下游继续"),
        });
    }
    Ok(MutationPlan {
        keep_downstream: has_downstream && strategy == DownstreamConflictStrategy::KeepDownstream,
        allow_update: has_downstream,
        deletion: (strategy == DownstreamConflictStrategy::DeleteDownstream).then_some(
            VideoPromptDeletionEffects {
                deleted_prompt_ids: dependencies.prompt_ids,
                deleted_image_ids: dependencies.image_ids,
                deleted_video_ids: dependencies.video_ids,
            },
        ),
    })
}

async fn apply_prompt_mutation(
    tx: &DatabaseTransaction,
    user_id: i64,
    prompt: ChapterVideoPromptRecord,
    mutation: VideoPromptMutation,
    optimization: Option<OptimizationPublication>,
    operation: &str,
) -> Result<VideoPromptMutationOutcome, AppError> {
    let strategy = match &mutation {
        VideoPromptMutation::Update { input, .. } => input.downstream_strategy,
        VideoPromptMutation::Delete {
            downstream_strategy,
        } => *downstream_strategy,
    };
    let plan = plan_mutation(tx, prompt.id, strategy, operation).await?;
    let updating = match mutation {
        VideoPromptMutation::Update { input } => {
            save_prompt(
                tx,
                &prompt,
                input,
                optimization,
                plan.allow_update,
                plan.deletion.as_ref(),
            )
            .await?;
            true
        }
        VideoPromptMutation::Delete { .. } => false,
    };
    let mut deletion = plan.deletion.unwrap_or_default();
    let cancelled_workflows = delete_dependencies(tx, user_id, &deletion).await?;
    let updated_prompt = if updating {
        let row = required_prompt(tx, prompt.id).await?;
        Some(ChapterVideoPromptSummary::from(&row))
    } else {
        consistency::delete_chapter_video_prompts_with_policy(
            tx,
            &[prompt.id],
            plan.keep_downstream,
        )
        .await?;
        deletion.deleted_prompt_ids.insert(0, prompt.id);
        None
    };
    Ok(VideoPromptMutationOutcome {
        prompt: updated_prompt,
        deletion,
        cancelled_workflows,
    })
}

async fn save_prompt(
    tx: &DatabaseTransaction,
    prompt: &ChapterVideoPromptRecord,
    input: UpdateChapterVideoPromptInput,
    optimization: Option<OptimizationPublication>,
    allow_downstream: bool,
    deletion: Option<&VideoPromptDeletionEffects>,
) -> Result<(), AppError> {
    require_prompt_version(prompt, &input.expected_updated_at)?;
    if input.is_empty() {
        return Err(AppError::InvalidArgument(
            "至少需要更新一个视频提示词字段".into(),
        ));
    }
    let patch = ChapterVideoPromptPatch {
        visual_prompt: input.visual_prompt,
        motion_prompt: input.motion_prompt,
        negative_prompt: input.negative_prompt,
        duration_secs: input.duration_secs,
        ..Default::default()
    };
    if let Some(publication) = optimization {
        if publication.expected_deletion.as_ref() != deletion {
            return Err(AppError::InvalidState {
                current: "video_prompt_dependencies_changed".into(),
                operation: "下游产物已变化，请刷新后重试优化".into(),
            });
        }
        let audit = publication.generation_run;
        let run_id = audit.checkpoint.workflow_run_id.ok_or_else(|| {
            AppError::InvalidArgument("视频提示词优化发布缺少 workflow_run_id".into())
        })?;
        let run = workflow::locked_workflow_run_by_id(tx, run_id).await?;
        if run.workflow_kind != a4n_video::VIDEO_PROMPT_OPTIMIZATION_WORKFLOW_KIND
            || run.project_id != Some(prompt.project_id)
            || run.chapter_id != Some(prompt.chapter_id)
            || run.scope_table.as_deref() != Some("chapter_video_prompt")
            || run.scope_id != Some(prompt.id)
            || run.status != WORKFLOW_STATUS_RUNNING
            || run.current_step_key != audit.checkpoint.call_key
            || run.input_fingerprint_json != audit.checkpoint.input_fingerprint_json
        {
            return Err(AppError::InvalidArgument(
                "视频提示词优化工作流与待发布结果不一致".into(),
            ));
        }
        read_models::update_chapter_video_prompt_with_generation_run_checkpoint_expected(
            tx,
            prompt.id,
            patch,
            Some(publication.metadata),
            allow_downstream,
            Some(&input.expected_updated_at),
            audit,
        )
        .await?;
    } else {
        read_models::update_chapter_video_prompt_with_policy_expected(
            tx,
            prompt.id,
            patch,
            allow_downstream,
            &input.expected_updated_at,
        )
        .await?;
    }
    Ok(())
}

async fn delete_dependencies(
    tx: &DatabaseTransaction,
    user_id: i64,
    deletion: &VideoPromptDeletionEffects,
) -> Result<Vec<WorkflowCancellationResult>, AppError> {
    let mut cancelled_workflows = Vec::new();
    for &video_id in &deletion.deleted_video_ids {
        let mut projects = video::missing_video_reference_project_ids(tx, video_id).await?;
        let record = video::generated_video_by_id(tx, video_id).await?;
        if let Some(record) = &record {
            projects.push(record.project_id);
        }
        if projects.is_empty() {
            return Err(AppError::NotFound("视频不存在".into()));
        }
        collaboration::verify_project_permissions(
            tx,
            &projects,
            user_id,
            ProjectAccessRole::Editor,
        )
        .await?;
        let Some(record) = record else {
            video::delete_missing_generated_video_references_with_effects_record(tx, video_id)
                .await?;
            continue;
        };
        if video::generated_video_is_pushed_source(tx, &record).await? {
            return Err(AppError::InvalidArgument(
                "该视频片段已推送到成片后处理，不能删除".into(),
            ));
        }
        let key = a4n_video::video_provider_workflow_business_key(video_id)
            .map_err(AppError::InvalidArgument)?;
        if let Some(run) =
            workflow::latest_workflow_run_by_business_key_for_update(tx, &key).await?
        {
            let cancelled = workflow::cancel_workflow_run_persistence(
                tx,
                run.id,
                VIDEO_PROMPT_DEPENDENCY_VIDEO_DELETION_REASON,
            )
            .await?;
            if cancelled.cancelled {
                if cancelled
                    .interrupted_generated_video_ids
                    .contains(&video_id)
                    && (record.status == VIDEO_STATUS_CANCELLED
                        || (!is_video_status_final_for_cancel_interrupt(&record.status)
                            && record
                                .provider_job_id
                                .as_deref()
                                .is_none_or(|id| id.trim().is_empty())))
                {
                    let count = generation::cancel_runs_for_target(
                        tx,
                        "generated_video",
                        video_id,
                        VIDEO_PROMPT_DEPENDENCY_VIDEO_DELETION_REASON.to_owned(),
                    )
                    .await
                    .map_err(VideoDbError::from)?;
                    a4n_video::ensure_provider_generation_run_updated(
                        video_id,
                        count,
                        "取消 provider 视频生成",
                    )
                    .map_err(AppError::InvalidArgument)?;
                }
                cancelled_workflows.push(WorkflowCancellationResult {
                    workflow_run_id: cancelled.workflow_run_id,
                    active_task_id: cancelled.active_task_id,
                    interrupted_generated_video_ids: cancelled
                        .interrupted_generated_video_ids
                        .into_iter()
                        .filter(|id| !deletion.deleted_video_ids.contains(id))
                        .collect(),
                    already_terminal: cancelled.already_terminal,
                    cancelled: true,
                });
            }
        }
        video::delete_video_tail_frame_assets(tx, video_id).await?;
        video::delete_generated_video_record_with_cleanup(tx, video_id).await?;
    }
    for &image_id in &deletion.deleted_image_ids {
        video::delete_generated_image_record_with_cleanup(tx, image_id).await?;
    }
    consistency::delete_chapter_video_prompts_with_policy(tx, &deletion.deleted_prompt_ids, true)
        .await?;
    Ok(cancelled_workflows)
}

async fn required_prompt(
    tx: &DatabaseTransaction,
    prompt_id: i64,
) -> Result<ChapterVideoPromptRecord, VideoDbError> {
    read_models::chapter_video_prompt_by_id(tx, prompt_id)
        .await?
        .ok_or_else(|| VideoDbError::NotFound("视频提示词不存在".into()))
}

fn require_prompt_version(
    prompt: &ChapterVideoPromptRecord,
    expected_updated_at: &str,
) -> Result<(), AppError> {
    if prompt.updated_at.to_string() != expected_updated_at.trim() {
        return Err(AppError::InvalidArgument(
            "视频提示词已被其他操作修改，请刷新后重试".into(),
        ));
    }
    Ok(())
}
