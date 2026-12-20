use std::{borrow::Cow, collections::HashSet};

use a4n_db::{ConnectionTrait, TransactionTrait, video::VideoDbError, workflow};
use a4n_domain::{
    collaboration::ProjectAccessRole,
    video_prompt::{
        ChapterVideoPromptRecord, ChapterVideoPromptRecordFields, ChapterVideoPromptSyncDraft,
        ChapterVideoPromptSyncPolicy, PROMPT_TYPE_FRAME_SEGMENT_PLAN,
        PreparedVideoPromptGenerationTrace, STATUS_COMPLETED, WORKFLOW_MODE_SHARED_SEGMENT_PLAN,
    },
    workflow::{WORKFLOW_STATUS_COMPLETED, WORKFLOW_STATUS_RUNNING},
};
use a4n_error::AppError;
use a4n_video_contract::{
    VideoSegmentExecutionRecipeV1, VideoSegmentPlanDraftCheckpoint, VideoSegmentPlanV2,
    VideoShootingScriptIdentityV1, chapter_generation::FRAME_SEGMENT_PLAN_CONTRACT_VERSION,
    load_video_segment_plan_draft_recipe_state, validate_video_segment_plan_identity,
    validate_video_segment_recipes_for_plan, video_segment_plan_from_metadata,
    video_segment_plan_visual_prompt, video_segment_recipes_from_metadata,
};
use a4n_video_host_contract::segment_plan::{
    VIDEO_SEGMENT_PLAN_SHOT_PREFIX, VIDEO_SEGMENT_PLAN_WORKFLOW_KIND,
    video_segment_plan_execution_identity,
};
use serde_json::{Value, json};

use crate::VideoRecordApplication;

mod recipes;
use self::recipes::{
    merge_incremental_segment_plan, segment_plan_covers_required_shots,
    select_video_segment_recipe_state_by_shots, video_segment_recipes_from_draft_for_final_plan,
};

pub(super) struct PublishedVideoSegmentPlan {
    pub segments: Vec<VideoSegmentPlanV2>,
    pub recipes: Vec<VideoSegmentExecutionRecipeV1>,
    pub source: VideoShootingScriptIdentityV1,
}

impl PublishedVideoSegmentPlan {
    pub(super) fn from_record(row: &ChapterVideoPromptRecord) -> Result<Self, AppError> {
        let metadata = row.metadata_json.as_ref().ok_or_else(|| {
            AppError::InvalidArgument("已有共享片段规划缺少 metadata_json".into())
        })?;
        let segments =
            video_segment_plan_from_metadata(metadata).map_err(AppError::InvalidArgument)?;
        let identity = &metadata["video_execution_identity"];
        validate_video_segment_plan_identity(identity, &segments)
            .map_err(AppError::InvalidArgument)?;
        let style = segment_plan_style(row)?;
        let recipes = video_segment_recipes_from_metadata(Some(metadata))
            .map_err(AppError::InvalidArgument)?;
        validate_video_segment_recipes_for_plan(&recipes, &segments, style)
            .map_err(AppError::InvalidArgument)?;
        let source = serde_json::from_value(identity["shooting_script_identity"].clone()).map_err(
            |error| AppError::InvalidArgument(format!("已有片段规划的拍摄剧本来源无效: {error}")),
        )?;
        Ok(Self {
            segments,
            recipes,
            source,
        })
    }
}

pub(super) fn segment_plan_style(row: &ChapterVideoPromptRecord) -> Result<&str, AppError> {
    row.style
        .as_deref()
        .map(str::trim)
        .filter(|style| !style.is_empty())
        .ok_or_else(|| AppError::InvalidArgument("已有共享片段规划缺少 style".into()))
}

pub(crate) struct PublishVideoSegmentPlanInput<'a> {
    pub project_id: i64,
    pub chapter_id: i64,
    pub workflow_run_id: i64,
    pub style: Cow<'a, str>,
    pub prompt_output_language: Cow<'a, str>,
    pub duration_secs: i32,
    pub aspect_ratio: Cow<'a, str>,
    pub source_metadata: Cow<'a, Value>,
    pub shooting_script_identity: Cow<'a, VideoShootingScriptIdentityV1>,
    pub source_shot_order: Cow<'a, [String]>,
    pub source_complete: bool,
    pub merge_with_published: bool,
    pub stage_outputs: Value,
    pub publication: VideoSegmentPlanPublication<'a>,
}

pub(crate) enum VideoSegmentPlanPublication<'a> {
    Partial {
        reused_source_shot_ids: Vec<String>,
    },
    Complete {
        updated_segments: Cow<'a, [VideoSegmentPlanV2]>,
        scoped_segment_plan_sha256: String,
        scoped_segment_count: usize,
        trace: Option<PreparedVideoPromptGenerationTrace>,
    },
}

pub(super) async fn load_published_segment_plan(
    db: &impl ConnectionTrait,
    project_id: i64,
    chapter_id: i64,
) -> Result<Option<PublishedVideoSegmentPlan>, AppError> {
    let rows = segment_plan_records(db, project_id, chapter_id).await?;
    published_segment_plan_from_records(&rows)
}

pub(super) async fn segment_plan_records(
    db: &impl ConnectionTrait,
    project_id: i64,
    chapter_id: i64,
) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
    Ok(
        a4n_db::video::read_models::chapter_video_prompt_segment_plan_records(
            db,
            project_id,
            chapter_id,
            WORKFLOW_MODE_SHARED_SEGMENT_PLAN,
            PROMPT_TYPE_FRAME_SEGMENT_PLAN,
            false,
        )
        .await?,
    )
}

pub(super) fn published_segment_plan_from_records(
    rows: &[ChapterVideoPromptRecord],
) -> Result<Option<PublishedVideoSegmentPlan>, AppError> {
    rows.iter()
        .filter(|row| row.status == STATUS_COMPLETED)
        .max_by_key(|row| row.id)
        .map(PublishedVideoSegmentPlan::from_record)
        .transpose()
}

pub(super) fn require_segment_plan_run(
    run: &a4n_db_models::models::generation::workflow_run::Model,
    project_id: i64,
    chapter_id: i64,
) -> Result<(), AppError> {
    if run.project_id != Some(project_id)
        || run.chapter_id != Some(chapter_id)
        || run.workflow_kind != VIDEO_SEGMENT_PLAN_WORKFLOW_KIND
        || run.mode.as_deref() != Some(WORKFLOW_MODE_SHARED_SEGMENT_PLAN)
    {
        return Err(AppError::Forbidden("片段规划不属于当前章节的工作流".into()));
    }
    if run.status != WORKFLOW_STATUS_RUNNING {
        return Err(AppError::InvalidState {
            current: run.status.clone(),
            operation: "执行片段规划".into(),
        });
    }
    Ok(())
}

impl VideoRecordApplication {
    pub(super) async fn begin_segment_plan_publication(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
        workflow_run_id: i64,
    ) -> Result<a4n_db::DatabaseTransaction, AppError> {
        let txn = self.database.connection().begin().await?;
        a4n_db::collaboration::verify_project_permission(
            &txn,
            project_id,
            user_id,
            ProjectAccessRole::Editor,
        )
        .await?;
        a4n_db::generation::require_project_lifecycle_active(&txn, user_id, project_id)
            .await
            .map_err(VideoDbError::from)?;
        a4n_db::video::prompts::consistency::lock_chapter_video_prompt_scope(&txn, chapter_id)
            .await?;
        let run = workflow::locked_workflow_run_by_id(&txn, workflow_run_id).await?;
        require_segment_plan_run(&run, project_id, chapter_id)?;
        Ok(txn)
    }

    pub(crate) async fn publish_shared_segment_plan(
        &self,
        user_id: i64,
        input: PublishVideoSegmentPlanInput<'_>,
    ) -> Result<Vec<ChapterVideoPromptRecord>, AppError> {
        let txn = self
            .begin_segment_plan_publication(
                user_id,
                input.project_id,
                input.chapter_id,
                input.workflow_run_id,
            )
            .await?;
        let previous = if input.merge_with_published {
            Some(
                load_published_segment_plan(&txn, input.project_id, input.chapter_id)
                    .await?
                    .ok_or_else(|| AppError::InvalidState {
                        current: "missing_previous_segment_plan".into(),
                        operation: "合并已发布的片段规划".into(),
                    })?,
            )
        } else {
            None
        };
        let partial = matches!(
            input.publication,
            VideoSegmentPlanPublication::Partial { .. }
        );
        let ((draft_segments, draft_recipes), updated_ids, trace) = match input.publication {
            VideoSegmentPlanPublication::Partial {
                reused_source_shot_ids,
            } => {
                let (segments, recipes, _, _) = load_video_segment_plan_draft_recipe_state(
                    &draft_checkpoints(&txn, input.workflow_run_id).await?,
                    &input.style,
                )?;
                let reused = reused_source_shot_ids.into_iter().collect::<HashSet<_>>();
                let updated_ids = segments
                    .iter()
                    .filter(|segment| !reused.contains(&segment.source_shot_id))
                    .map(|segment| segment.source_shot_id.clone())
                    .collect::<HashSet<_>>();
                let selected = select_video_segment_recipe_state_by_shots(
                    segments,
                    recipes,
                    &updated_ids,
                    &input.style,
                )?;
                (selected, updated_ids, None)
            }
            VideoSegmentPlanPublication::Complete {
                updated_segments,
                scoped_segment_plan_sha256,
                scoped_segment_count,
                trace,
            } => {
                if trace
                    .as_ref()
                    .is_some_and(|trace| trace.workflow_run_id != Some(input.workflow_run_id))
                {
                    return Err(AppError::InvalidArgument(
                        "片段规划生成记录的工作流不一致".into(),
                    ));
                }
                let updated_ids = updated_segments
                    .iter()
                    .map(|segment| segment.source_shot_id.clone())
                    .collect::<HashSet<_>>();
                let recipes = if updated_segments.is_empty() {
                    if previous.is_none() {
                        return Err(AppError::InvalidState {
                            current: "missing_previous_segment_plan".into(),
                            operation: "复用已完成场景的片段规划".into(),
                        });
                    }
                    Vec::new()
                } else {
                    let (draft_segments, draft_recipes, _, _) =
                        load_video_segment_plan_draft_recipe_state(
                            &draft_checkpoints(&txn, input.workflow_run_id).await?,
                            &input.style,
                        )?;
                    let (draft_segments, draft_recipes) =
                        select_video_segment_recipe_state_by_shots(
                            draft_segments,
                            draft_recipes,
                            &updated_ids,
                            &input.style,
                        )?;
                    video_segment_recipes_from_draft_for_final_plan(
                        &draft_segments,
                        &draft_recipes,
                        &updated_segments,
                        &input.style,
                        &input.prompt_output_language,
                    )?
                };
                save_final_checkpoint(
                    &txn,
                    input.workflow_run_id,
                    scoped_segment_plan_sha256,
                    scoped_segment_count,
                )
                .await?;
                ((updated_segments.into_owned(), recipes), updated_ids, trace)
            }
        };
        let (segments, recipes) = merge_incremental_segment_plan(
            previous
                .as_ref()
                .map(|plan| (plan.segments.as_slice(), plan.recipes.as_slice())),
            draft_segments,
            draft_recipes,
            &input.style,
            &input.source_shot_order,
        )?;
        let mut source = input.shooting_script_identity.into_owned();
        if let Some(previous) = previous {
            source
                .carry_forward_sources(&previous.source, &updated_ids)
                .map_err(AppError::InvalidArgument)?;
        }
        let execution_identity = video_segment_plan_execution_identity(
            &source,
            &segments,
            &input.style,
            input.duration_secs,
            &input.aspect_ratio,
        )
        .map_err(AppError::InvalidArgument)?;
        let plan_complete = !partial
            && input.source_complete
            && segment_plan_covers_required_shots(&segments, &input.source_shot_order);
        let metadata = json!({
            "contract_version": FRAME_SEGMENT_PLAN_CONTRACT_VERSION,
            "video_execution_identity": execution_identity,
            "stage_outputs": input.stage_outputs,
            "segments": segments,
            "segment_recipes": recipes,
            "plan_complete": plan_complete,
            "source": input.source_metadata,
        });
        let draft = ChapterVideoPromptSyncDraft {
            fields: ChapterVideoPromptRecordFields {
                project_id: input.project_id,
                chapter_id: input.chapter_id,
                workflow_mode: WORKFLOW_MODE_SHARED_SEGMENT_PLAN.into(),
                style: Some(input.style.into_owned()),
                prompt_type: PROMPT_TYPE_FRAME_SEGMENT_PLAN.into(),
                shot_number: 0,
                title: Some("视频片段规划".into()),
                scene_summary: None,
                visual_prompt: video_segment_plan_visual_prompt(Some(&metadata))
                    .map_err(AppError::InvalidArgument)?,
                motion_prompt: None,
                negative_prompt: None,
                duration_secs: input.duration_secs,
                aspect_ratio: Some(input.aspect_ratio.into_owned()),
                reference_image_ids_json: Some(json!([])),
                metadata_json: Some(metadata),
            },
            generation_trace: trace,
        };
        let rows = a4n_db::video::read_models::sync_chapter_video_prompts_in_transaction(
            &txn,
            input.project_id,
            input.chapter_id,
            vec![draft],
            ChapterVideoPromptSyncPolicy::default(),
        )
        .await?;
        txn.commit().await?;
        Ok(if partial { Vec::new() } else { rows })
    }
}

pub(crate) async fn draft_checkpoints(
    db: &impl a4n_db::DbExecutor,
    run_id: i64,
) -> Result<Vec<VideoSegmentPlanDraftCheckpoint>, VideoDbError> {
    Ok(a4n_db::video::video_segment_plan_draft_checkpoints(
        db,
        run_id,
        VIDEO_SEGMENT_PLAN_SHOT_PREFIX,
    )
    .await?
    .into_iter()
    .map(|checkpoint| VideoSegmentPlanDraftCheckpoint {
        step_key: checkpoint.step_key,
        extra_json: checkpoint.extra_json,
        parsed_output_json: checkpoint.parsed_output_json,
        artifacts_json: checkpoint.artifacts_json,
    })
    .collect())
}

async fn save_final_checkpoint(
    txn: &impl ConnectionTrait,
    workflow_run_id: i64,
    scoped_segment_plan_sha256: String,
    scoped_segment_count: usize,
) -> Result<(), AppError> {
    let fingerprint = json!({
        "schema_version": 3,
        "segment_plan_sha256": scoped_segment_plan_sha256,
    });
    workflow::upsert_workflow_checkpoint_in_transaction(
        txn,
        workflow::UpsertWorkflowCheckpointInput {
            workflow_run_id,
            step_key: "video_segment_plan.final".into(),
            step_order: 299,
            status: WORKFLOW_STATUS_COMPLETED.into(),
            input_fingerprint_sha256: Some(
                a4n_db::generation::generation_checkpoint_fingerprint_sha256(&fingerprint)?,
            ),
            input_fingerprint_json: Some(fingerprint),
            checkpoint_json: Some(json!({"segment_count": scoped_segment_count})),
            artifacts_json: None,
            generation_run_ids_json: None,
            error_message: None,
            completed: true,
        },
    )
    .await?;
    Ok(())
}
