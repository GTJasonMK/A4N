use std::collections::{HashMap, HashSet};

use a4n_api_contract::video::ChapterVideoPromptSummary;
use a4n_db::{
    DatabaseTransaction, TransactionTrait,
    video::{
        VideoDbError, chapter_video_prompt_scope_by_id,
        prompts::consistency::lock_chapter_video_prompt_scope, read_models,
    },
};
use a4n_domain::{
    chapter::ResolvedChapterSource, collaboration::ProjectAccessRole,
    shooting_script::project_visual_plan_for_shooting_script,
    video_prompt::ChapterVideoPromptRecord,
};
use a4n_error::AppError;
use a4n_video_contract::{
    VideoExecutionProjectionV3, VideoSegmentPlanV2, VideoShootingScriptIdentityV1,
    propagate_adopted_video_change, validate_video_segment_recipes_for_plan,
};
use a4n_video_host_contract::{
    preparation::VideoSegmentPlanShot,
    segment_plan::{video_projection_from_shooting_script, video_segment_plan_execution_identity},
};
use a4n_video_record_worker_contract::{
    UpdateVideoSegmentPlanInput, VIDEO_SEGMENT_PLAN_UPDATE_OPERATION,
};
use a4n_worker_contract::{WorkerEnvelope, WorkerFailure, validate_optional_project_scope};
use a4n_worker_db_adapter::map_app_error;

use crate::{WorkerState, validate_request, video_error};

use super::{
    projection::validate_segment_plan_against_shots,
    publication::{PublishedVideoSegmentPlan, segment_plan_style},
    validation::validate_segment_plan,
};

impl WorkerState {
    pub(crate) async fn update_chapter_video_segment_plan(
        &self,
        request: WorkerEnvelope<UpdateVideoSegmentPlanInput>,
    ) -> Result<ChapterVideoPromptSummary, WorkerFailure> {
        validate_request(&request, VIDEO_SEGMENT_PLAN_UPDATE_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        let payload = request.payload;
        WorkerFailure::require_positive_id(payload.prompt_id, "prompt_id")?;
        let db = self.database.connection();
        let (project_id, chapter_id) = chapter_video_prompt_scope_by_id(db, payload.prompt_id)
            .await
            .map_err(video_error)?
            .ok_or_else(|| WorkerFailure::not_found("视频提示词不存在"))?;
        validate_optional_project_scope(request.project_id, project_id)?;
        let row = async {
            let tx = db.begin().await?;
            a4n_db::collaboration::verify_project_permission(
                &tx, project_id, user_id, ProjectAccessRole::Editor,
            )
            .await?;
            a4n_db::generation::require_project_lifecycle_active_for_update(&tx, user_id, project_id)
                .await
                .map_err(VideoDbError::from)?;
            lock_chapter_video_prompt_scope(&tx, chapter_id).await?;
            let current = read_models::chapter_video_prompt_by_id(&tx, payload.prompt_id)
                .await?
                .ok_or_else(|| AppError::NotFound("视频提示词不存在".into()))?;
            let expected_updated_at = &payload.input.expected_updated_at;
            if expected_updated_at != &current.updated_at.to_string() {
                return Err(AppError::InvalidState {
                    current: format!(
                        "segment_plan_updated_at_conflict:expected={expected_updated_at},current={}",
                        current.updated_at,
                    ),
                    operation: "编辑片段规划".into(),
                });
            }
            let source = a4n_db::project::resolve_video_chapter_source(&tx, project_id, chapter_id)
                .await?;
            read_models::validate_current_shared_segment_plan(
                &tx, &current, project_id, chapter_id, &source.content_sha256,
            )
            .await?;
            let edited = apply_segment_plan_edit(&tx, current, &source, payload.input.segments)
                .await?;
            tx.commit().await?;
            Ok(edited)
        }
        .await
        .map_err(map_app_error)?;
        Ok(ChapterVideoPromptSummary::from(&row))
    }
}

async fn apply_segment_plan_edit(
    tx: &DatabaseTransaction,
    mut current: ChapterVideoPromptRecord,
    source: &ResolvedChapterSource,
    segments: Vec<VideoSegmentPlanV2>,
) -> Result<ChapterVideoPromptRecord, AppError> {
    let PublishedVideoSegmentPlan {
        segments: previous,
        mut recipes,
        source: previous_source,
    } = PublishedVideoSegmentPlan::from_record(&current)?;
    let mut segments: Vec<_> = segments
        .into_iter()
        .map(validate_segment_plan)
        .collect::<Result<_, _>>()?;
    validate_segment_plan_edit_identity(&previous, &segments)?;
    let changed_shots: HashSet<_> = previous
        .iter()
        .zip(&segments)
        .filter(|(before, after)| before != after)
        .map(|(_, after)| after.source_shot_id.clone())
        .collect();
    if changed_shots.is_empty() {
        return Ok(read_models::with_video_plan_source_sync(tx, current).await?);
    }

    let mut projection = edit_source_projection(tx, source, &changed_shots).await?;
    let shots: Vec<_> = projection
        .shots()
        .filter(|shot| changed_shots.contains(&shot.source_shot_id))
        .map(VideoSegmentPlanShot::from)
        .collect();
    let directors: HashMap<_, _> = shots
        .iter()
        .map(|shot| {
            (
                shot.source_shot_id.as_ref(),
                shot.director_constraints.as_ref(),
            )
        })
        .collect();
    let mut changed_segments = Vec::with_capacity(changed_shots.len());
    for segment in segments
        .iter_mut()
        .filter(|segment| changed_shots.contains(&segment.source_shot_id))
    {
        let director = directors
            .get(segment.source_shot_id.as_str())
            .ok_or_else(|| {
                AppError::InvalidArgument(format!(
                    "当前拍摄剧本不存在镜头 {}",
                    segment.source_shot_id
                ))
            })?;
        segment.director_constraints = Some((*director).clone());
        segment.duration_secs = director
            .video_duration_secs()
            .map_err(AppError::InvalidArgument)?;
        segment.aspect_ratio = director
            .frame
            .aspect_ratio()
            .map_err(AppError::InvalidArgument)?;
        changed_segments.push(segment.clone());
    }
    validate_segment_plan_against_shots(&changed_segments, &shots)?;
    projection
        .shooting_script_identity
        .carry_forward_sources(&previous_source, &changed_shots)
        .map_err(AppError::InvalidArgument)?;

    let style = segment_plan_style(&current)?;
    let aspect_ratio = current
        .aspect_ratio
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| AppError::InvalidArgument("当前片段规划缺少 aspect_ratio".into()))?;
    let identity = video_segment_plan_execution_identity(
        &projection.shooting_script_identity,
        &segments,
        style,
        current.duration_secs,
        aspect_ratio,
    )
    .map_err(AppError::InvalidArgument)?;
    let mut invalidated_adoptions = Vec::new();
    for ((before, after), recipe) in previous.iter().zip(&segments).zip(&mut recipes) {
        if before != after {
            recipe.duration_secs = after.duration_secs;
            recipe.duration_secs_options = vec![after.duration_secs];
            recipe.aspect_ratio = after.aspect_ratio.clone();
            invalidated_adoptions.push((recipe.segment_number, recipe.adopted_video_id.take()));
        }
    }
    for (number, adopted) in invalidated_adoptions {
        propagate_adopted_video_change(&mut recipes, number, adopted, None);
    }
    validate_video_segment_recipes_for_plan(&recipes, &segments, style)
        .map_err(AppError::InvalidArgument)?;
    let mut metadata = current.metadata_json.take().ok_or_else(|| {
        AppError::InvalidArgument("当前片段规划缺少结构化 metadata_json，不能编辑".into())
    })?;
    let root = metadata
        .as_object_mut()
        .ok_or_else(|| AppError::InvalidArgument("当前片段规划 metadata_json 必须是对象".into()))?;
    root.insert("segments".into(), serde_json::to_value(&segments)?);
    root.insert("segment_recipes".into(), serde_json::to_value(recipes)?);
    root.insert("video_execution_identity".into(), identity);
    root.remove("stale_source_shot_ids");
    Ok(
        read_models::update_chapter_video_segment_plan_in_transaction(tx, &current, metadata)
            .await?,
    )
}

async fn edit_source_projection(
    tx: &DatabaseTransaction,
    source: &ResolvedChapterSource,
    changed_shots: &HashSet<String>,
) -> Result<VideoExecutionProjectionV3, AppError> {
    let confirmed =
        a4n_db::chapter_visual_plan::confirmed_chapter_visual_plan_for_source(tx, source).await?;
    let script = a4n_db::shooting_script::chapter_shooting_script_for_source(tx, source)
        .await?
        .zip(confirmed)
        .filter(|(script, plan)| script.matches_visual_plan(plan));
    let Some((script, confirmed)) = script else {
        return Err(AppError::NotFound(format!(
            "视频项目 {} 的第 {} 章（章节 ID {}）未找到与当前来源版本匹配的拍摄剧本；请在本项目的“拍摄剧本”阶段生成场景",
            source.requested_project_id, source.chapter_number, source.source_chapter_id,
        )));
    };
    let director = project_visual_plan_for_shooting_script(&confirmed.plan, &[])
        .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
    if script
        .script
        .plan_sync(&director)
        .stale_shot_ids
        .iter()
        .any(|id| changed_shots.contains(id))
    {
        return Err(AppError::InvalidArgument(
            "请先更新目标镜头的拍摄剧本，再编辑其片段规划".into(),
        ));
    }
    let record = script.record;
    video_projection_from_shooting_script(
        &script.script,
        VideoShootingScriptIdentityV1 {
            record_id: record.id,
            revision: record.revision,
            source_revision_key: record.source_revision_key,
            source_content_sha256: record.source_content_sha256,
            script_sha256: record.script_sha256,
            shot_fingerprints: script.script.shot_content_fingerprints(&director)?,
        },
    )
}

fn validate_segment_plan_edit_identity(
    current: &[VideoSegmentPlanV2],
    requested: &[VideoSegmentPlanV2],
) -> Result<(), AppError> {
    if current.len() != requested.len() || requested.is_empty() {
        return Err(AppError::InvalidArgument(
            "片段规划编辑不能新增、删除或重排片段".to_string(),
        ));
    }
    for (index, (before, after)) in current.iter().zip(requested).enumerate() {
        let identity_unchanged = before.schema_version == after.schema_version
            && before.segment_number == after.segment_number
            && before.source_shot_id == after.source_shot_id
            && before.segment_index_in_shot == after.segment_index_in_shot
            && before.shot_segment_count == after.shot_segment_count
            && before.source_span_ids == after.source_span_ids
            && before.duration_secs == after.duration_secs
            && before.aspect_ratio == after.aspect_ratio
            && before.reference_image_ids == after.reference_image_ids
            && before.director_constraints == after.director_constraints;
        if !identity_unchanged {
            return Err(AppError::InvalidArgument(format!(
                "片段规划第 {} 项包含不可编辑的来源或派生字段",
                index + 1
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn editable_segment_fixture() -> VideoSegmentPlanV2 {
        serde_json::from_value(json!({
            "director_constraints": null,
            "schema_version": "video_segment_plan_v2",
            "segment_number": 1,
            "source_shot_id": "shot-1",
            "segment_index_in_shot": 1,
            "shot_segment_count": 1,
            "covered_beat_ids": ["beat-1"],
            "title": "片段",
            "scene_summary": "场景",
            "blocking_summary": "走位",
            "spatial_anchors": [{"anchor": "门口", "usage": "建立空间"}],
            "emotion_action_goals": [],
            "video_intent": {
                "hook": "钩子",
                "audience_effect": "效果",
                "rhythm": "节奏",
                "visual_priority": "重点"
            },
            "emotional_arc": {
                "start": "开始",
                "turn": "转折",
                "end": "结束",
                "function": "功能"
            },
            "performance_plan": {
                "movement_path": "路径",
                "body_performance": "身体",
                "gaze_and_hands": "视线",
                "pause_or_reaction": "反应",
                "camera_relationship": "关系",
                "time_blocks": [],
                "action_script": []
            },
            "material_coverage": {
                "required_entities": [],
                "missing_or_weak_references": [],
                "risk_note": "风险"
            },
            "transition_to_next": null,
            "source_span_ids": ["span-1"],
            "duration_secs": 6,
            "aspect_ratio": "16:9",
            "reference_image_ids": []
        }))
        .unwrap()
    }

    #[test]
    fn segment_plan_edit_keeps_content_editable_but_identity_read_only() {
        let before = editable_segment_fixture();
        let mut edited = before.clone();
        edited.title = "新的片段".to_string();
        assert!(
            validate_segment_plan_edit_identity(std::slice::from_ref(&before), &[edited]).is_ok()
        );

        let mut identity_change = before.clone();
        identity_change.source_shot_id = "shot-2".to_string();
        let error = validate_segment_plan_edit_identity(&[before], &[identity_change]).unwrap_err();
        assert!(error.to_string().contains("不可编辑"));
    }
}
