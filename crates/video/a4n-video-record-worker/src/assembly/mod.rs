use std::collections::{HashMap, HashSet};

use crate::{
    VideoRecordApplication,
    timeline::{reconcile_video_timeline, shared_plan_segments},
};
use a4n_api_contract::video::{
    AssemblyClipRecord, AssemblyPreviewPlan, AssemblyRecordsInput,
    VideoAssemblyPlanningApplicationPort,
};
use a4n_db::video::{VideoDbError, VideoTimelineSnapshot, read_models};
use a4n_db::{ConnectionTrait, DbExecutor};
use a4n_domain::collaboration::ProjectAccessRole;
use a4n_domain::media::GeneratedVideoRecord;
use a4n_domain::source_text_hash;
use a4n_domain::video_prompt::ChapterVideoPromptRecord;
use a4n_domain::video_workflow::{
    VIDEO_STATUS_COMPLETED, VIDEO_TYPE_ASSEMBLY_INSERT, WORKFLOW_MODE_MIXED,
    is_assembly_clip_video_type,
};
use a4n_error::AppError;
use a4n_video::assembly::push::{
    active_assembly_push_source_ids, assembly_push_records,
    ensure_insert_position_not_inside_pushed_prefix, validate_assembly_workflow_mode,
};
use a4n_video_contract::{
    VideoSegmentPlanV2, timeline::current_timeline_item_video_id,
    video_execution_segment_lineage_matches, video_segment_execution_identity,
    video_segment_recipes_for_plan_from_metadata,
};

mod clips;
mod order;
mod postprocess;
mod push;

use clips::{
    AssemblyClipOrderAnchor, assembly_clip_position, assembly_insert_metadata_with_position,
    next_assembly_insert_sort_order,
};
use order::{VideoTimelineAssemblyOrder, video_timeline_assembly_order_from_snapshot};

struct AssemblyVideoRecords {
    workflow_mode: String,
    clips: Vec<AssemblyClipRecord>,
}

#[async_trait::async_trait]
impl VideoAssemblyPlanningApplicationPort for VideoRecordApplication {
    async fn assembly_records(
        &self,
        user_id: i64,
        input: AssemblyRecordsInput,
    ) -> Result<Option<AssemblyPreviewPlan>, AppError> {
        self.verify_editor(input.project_id, user_id).await?;
        let (_, records) = load_assembly(
            self.database.executor(),
            input.project_id,
            input.chapter_id,
            &input.workflow_mode,
            &input.operation,
            false,
        )
        .await?;
        if records.clips.is_empty() {
            return Ok(None);
        }
        let (width, height, fps, duration_secs) = assembly_clip_media_properties(&records.clips)?;
        Ok(Some(AssemblyPreviewPlan {
            workflow_mode: records.workflow_mode,
            clips: records.clips,
            width,
            height,
            fps,
            duration_secs,
        }))
    }
}

fn assembly_clip_media_properties(
    clips: &[AssemblyClipRecord],
) -> Result<(i32, i32, i32, f32), AppError> {
    a4n_video::assembly_media_properties(clips.iter().map(|clip| {
        (
            clip.video_id,
            clip.duration_secs,
            clip.width,
            clip.height,
            clip.fps,
        )
    }))
    .map_err(AppError::InvalidArgument)
}

impl VideoRecordApplication {
    pub(super) async fn prepare_assembly_insert_position(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
        workflow_mode: &str,
        insert_after_video_id: Option<i64>,
        metadata: serde_json::Value,
    ) -> Result<(String, serde_json::Value), AppError> {
        self.verify_editor(project_id, user_id).await?;
        let (rows, assembly) = load_assembly(
            self.database.executor(),
            project_id,
            chapter_id,
            &workflow_mode,
            "导入衔接片段",
            true,
        )
        .await?;
        let clip_ids = assembly
            .clips
            .iter()
            .map(|clip| clip.video_id)
            .collect::<Vec<_>>();
        let pushes = assembly_push_records(&rows, &assembly.workflow_mode)
            .map_err(AppError::InvalidArgument)?;
        let active_source_ids = active_assembly_push_source_ids(
            pushes
                .iter()
                .map(|push| (push.status.as_str(), push.source_video_ids.as_slice())),
        );
        ensure_insert_position_not_inside_pushed_prefix(
            &clip_ids,
            &active_source_ids,
            insert_after_video_id,
        )
        .map_err(AppError::InvalidArgument)?;
        let anchors = assembly
            .clips
            .iter()
            .map(|clip| AssemblyClipOrderAnchor {
                video_id: clip.video_id,
                sort_order: clip.sort_order,
                shot_number: clip.shot_number,
            })
            .collect::<Vec<_>>();
        let (sort_order, insert_after_shot_number) =
            next_assembly_insert_sort_order(&anchors, insert_after_video_id)
                .map_err(AppError::InvalidArgument)?;
        let metadata = assembly_insert_metadata_with_position(
            Some(metadata),
            sort_order,
            insert_after_video_id,
            insert_after_shot_number,
        )
        .map_err(AppError::InvalidArgument)?;
        Ok((assembly.workflow_mode, metadata))
    }
}

async fn load_assembly(
    db: &impl DbExecutor,
    project_id: i64,
    chapter_id: i64,
    workflow_mode: &str,
    operation: &str,
    writable: bool,
) -> Result<(Vec<GeneratedVideoRecord>, AssemblyVideoRecords), AppError> {
    let source =
        a4n_db::video::chapter_video_source(db, project_id, chapter_id, operation, writable)
            .await?;
    let workflow_mode =
        validate_assembly_workflow_mode(workflow_mode).map_err(AppError::InvalidArgument)?;
    let rows = read_models::generated_videos_for_chapter(db, project_id, chapter_id).await?;
    let clips = if workflow_mode == WORKFLOW_MODE_MIXED {
        let plan = read_models::completed_shared_segment_plan_for_source_hash(
            db,
            project_id,
            chapter_id,
            &source_text_hash(&source.content),
        )
        .await?;
        let segments = plan.as_ref().map(shared_plan_segments).transpose()?;
        let snapshot =
            reconcile_video_timeline(db, project_id, chapter_id, segments.as_deref()).await?;
        let (plan, segments) = plan.zip(segments).ok_or_else(|| {
            AppError::InvalidArgument("当前章节没有可用的共享片段规划".to_string())
        })?;
        let order = video_timeline_assembly_order_from_snapshot(&snapshot)?;
        let prompt_bindings =
            a4n_db::video::chapter_video_prompt_video_binding_records_for_chapter(
                db, project_id, chapter_id,
            )
            .await?;
        let adopted = mixed_adopted_video_ids(&plan, &segments, &rows, &snapshot, prompt_bindings)?;
        assembly_clip_records_from_rows(
            &rows,
            project_id,
            chapter_id,
            workflow_mode,
            Some(&adopted),
            Some(&order),
        )?
    } else {
        assembly_clip_records_from_rows(&rows, project_id, chapter_id, workflow_mode, None, None)?
    };
    Ok((
        rows,
        AssemblyVideoRecords {
            workflow_mode: workflow_mode.to_string(),
            clips,
        },
    ))
}

async fn required_video(
    db: &impl ConnectionTrait,
    video_id: i64,
) -> Result<GeneratedVideoRecord, AppError> {
    if video_id <= 0 {
        return Err(AppError::InvalidArgument("视频 ID 必须为正整数".into()));
    }
    read_models::generated_video_by_id(db, video_id)
        .await?
        .ok_or_else(|| AppError::NotFound("视频不存在".into()))
}

async fn lock_assembly_editor(
    db: &impl DbExecutor,
    project_id: i64,
    user_id: i64,
) -> Result<(), AppError> {
    a4n_db::collaboration::verify_project_permission(
        db,
        project_id,
        user_id,
        ProjectAccessRole::Editor,
    )
    .await?;
    a4n_db::generation::require_project_owner_lifecycle_active_for_update(db, project_id)
        .await
        .map_err(VideoDbError::from)?;
    Ok(())
}

fn mixed_adopted_video_ids(
    plan: &ChapterVideoPromptRecord,
    segments: &[VideoSegmentPlanV2],
    videos: &[GeneratedVideoRecord],
    snapshot: &VideoTimelineSnapshot,
    prompt_bindings: Vec<(i64, Option<i64>)>,
) -> Result<HashSet<i64>, AppError> {
    let segments_by_number = segments
        .iter()
        .map(|segment| (segment.segment_number, segment))
        .collect::<HashMap<_, _>>();
    let videos_by_id = videos
        .iter()
        .map(|video| (video.id, video))
        .collect::<HashMap<_, _>>();
    let plan_style = plan
        .style
        .as_deref()
        .map(str::trim)
        .filter(|style| !style.is_empty())
        .ok_or_else(|| AppError::InvalidArgument("当前片段规划缺少 style".to_string()))?;
    let recipes =
        video_segment_recipes_for_plan_from_metadata(plan.metadata_json.as_ref(), plan_style)
            .map_err(AppError::InvalidArgument)?;
    let plan_identity = plan
        .metadata_json
        .as_ref()
        .and_then(|metadata| metadata.get("video_execution_identity"))
        .ok_or_else(|| AppError::InvalidArgument("当前片段规划缺少执行身份".to_string()))?;
    let mut adopted = HashSet::new();
    for recipe in &recipes {
        let Some(video_id) = recipe.adopted_video_id else {
            continue;
        };
        let segment_number = recipe.segment_number;
        let segment = segments_by_number.get(&segment_number).ok_or_else(|| {
            AppError::InvalidArgument(format!("片段 {segment_number} 的执行方案不属于当前规划"))
        })?;
        let expected_identity = video_segment_execution_identity(
            plan_identity.clone(),
            plan.id,
            recipe,
            (&segment.source_shot_id, segment.segment_index_in_shot),
        )
        .map_err(AppError::InvalidArgument)?;
        let Some(video) = videos_by_id.get(&video_id) else {
            continue;
        };
        if video.project_id == plan.project_id
            && video.chapter_id == Some(plan.chapter_id)
            && video.status == VIDEO_STATUS_COMPLETED
            && video
                .file_path
                .as_deref()
                .map(str::trim)
                .is_some_and(|path| !path.is_empty())
            && video.workflow_mode.as_deref() == Some(recipe.workflow_mode.as_str())
            && video_execution_segment_lineage_matches(
                video.metadata_json.as_ref(),
                &expected_identity,
            )
            && !adopted.insert(video_id)
        {
            return Err(AppError::InvalidArgument(format!(
                "视频 #{video_id} 被多个片段重复采用"
            )));
        }
    }
    let prompts_by_id = prompt_bindings.into_iter().collect::<HashMap<_, _>>();
    for item in snapshot.items.iter().filter(|item| {
        item.item_kind == a4n_db::video::TIMELINE_INSERTED_KIND
            && item.status == a4n_db::video::TIMELINE_ACTIVE_STATUS
    }) {
        let current_video_id = item
            .insert_plan_prompt_id
            .and_then(|prompt_id| prompts_by_id.get(&prompt_id).copied().flatten());
        let video_candidates = current_video_id
            .and_then(|id| videos_by_id.get(&id).copied())
            .map_or(&[][..], std::slice::from_ref);
        let Some(video_id) =
            current_timeline_item_video_id(item, current_video_id, video_candidates)?
        else {
            continue;
        };
        if !adopted.insert(video_id) {
            return Err(AppError::InvalidArgument(format!(
                "视频 #{video_id} 被多个时间线片段重复采用"
            )));
        }
    }
    Ok(adopted)
}

fn assembly_clip_records_from_rows(
    rows: &[GeneratedVideoRecord],
    project_id: i64,
    chapter_id: i64,
    workflow_mode: &str,
    adopted_video_ids: Option<&HashSet<i64>>,
    timeline_order: Option<&VideoTimelineAssemblyOrder>,
) -> Result<Vec<AssemblyClipRecord>, AppError> {
    let mut clips = rows
        .iter()
        .filter_map(|video| {
            let file_path = video.file_path.as_deref()?.trim();
            (video.project_id == project_id
                && video.chapter_id == Some(chapter_id)
                && if workflow_mode == WORKFLOW_MODE_MIXED {
                    adopted_video_ids.is_some_and(|ids| ids.contains(&video.id))
                        || (video.video_type == VIDEO_TYPE_ASSEMBLY_INSERT
                            && video.workflow_mode.as_deref() == Some(WORKFLOW_MODE_MIXED))
                } else {
                    video.workflow_mode.as_deref() == Some(workflow_mode)
                }
                && is_assembly_clip_video_type(&video.video_type)
                && video.status == VIDEO_STATUS_COMPLETED
                && !file_path.is_empty())
            .then_some((video, file_path))
        })
        .map(|(video, file_path)| {
            let timeline_display_index = if video.video_type == VIDEO_TYPE_ASSEMBLY_INSERT {
                None
            } else {
                timeline_order.and_then(|order| order.display_index_for_video(video))
            };
            if timeline_order.is_some()
                && video.video_type != VIDEO_TYPE_ASSEMBLY_INSERT
                && timeline_display_index.is_none()
            {
                return Err(AppError::InvalidArgument(format!(
                    "视频 #{} 不属于当前章节视频时间线",
                    video.id
                )));
            }
            let (shot_number, sort_order, insert_after_video_id) = assembly_clip_position(
                video.id,
                &video.video_type,
                video.metadata_json.as_ref(),
                timeline_display_index,
            )
            .map_err(AppError::InvalidArgument)?;
            Ok(AssemblyClipRecord {
                video_id: video.id,
                video_type: video.video_type.clone(),
                shot_number,
                sort_order,
                insert_after_video_id,
                file_path: file_path.to_string(),
                duration_secs: video.duration_secs,
                width: video.width,
                height: video.height,
                fps: video.fps,
            })
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    clips.sort_by(|left, right| {
        left.sort_order
            .total_cmp(&right.sort_order)
            .then_with(|| left.video_id.cmp(&right.video_id))
    });
    Ok(clips)
}

mod routes;
pub(super) use routes::routes;

#[cfg(test)]
mod tests;
