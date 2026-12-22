pub(super) mod editing;
mod generation;
mod projection;
mod reuse;
mod source;
mod source_projection;
mod validation;

pub use reuse::reusable_segment_plan_from_row;
pub use source_projection::video_projection_from_shooting_script;

use std::{borrow::Cow, collections::HashSet};

use a4n_domain::llm::parse_strict_json_response;
use a4n_error::AppError;
use a4n_video_contract::{
    VIDEO_SEGMENT_PLAN_V2, VideoExecutionShotV3, VideoSegmentPlanResponse, VideoSegmentPlanV2,
    VideoSegmentPlanV2 as VideoSegmentPlan,
};

#[derive(Debug)]
pub enum VideoSegmentPlanValidation<'a> {
    Shot {
        shot: &'a VideoExecutionShotV3,
        source_span_ids: Vec<String>,
        source: VideoSegmentPlanShotSource<'a>,
    },
    Stored {
        segments: Vec<VideoSegmentPlanV2>,
        source_span_ids: Vec<String>,
        expected_aspect_ratio: Cow<'a, str>,
    },
    Edit {
        segments: Vec<VideoSegmentPlanV2>,
    },
    AgainstShots {
        segments: Vec<VideoSegmentPlanV2>,
        shots: Vec<&'a VideoExecutionShotV3>,
    },
}

#[derive(Debug)]
pub enum VideoSegmentPlanShotSource<'a> {
    Generated { output: Cow<'a, str> },
    Published { segments: Vec<VideoSegmentPlanV2> },
}

use self::projection::{validate_segment_against_shot, validate_segment_plan_against_shots};
use self::validation::validate_segment_plan;

pub fn validate_video_segment_plan(
    validation: VideoSegmentPlanValidation<'_>,
) -> Result<Vec<VideoSegmentPlan>, AppError> {
    match validation {
        VideoSegmentPlanValidation::Shot {
            shot,
            source_span_ids,
            source,
        } => {
            let segment = match source {
                VideoSegmentPlanShotSource::Generated { output } => {
                    parse_video_segment_plan_shot(&output, shot)?
                }
                VideoSegmentPlanShotSource::Published { segments } => {
                    let [mut segment] = <[_; 1]>::try_from(segments).map_err(|_| {
                        AppError::InvalidArgument(format!(
                            "导演镜头 {} 必须对应一个片段，不能重新拆镜头",
                            shot.source_shot_id
                        ))
                    })?;
                    segment.schema_version = VIDEO_SEGMENT_PLAN_V2.into();
                    segment.segment_number = 1;
                    segment.transition_to_next = None;
                    segment.reference_image_ids.clear();
                    segment
                }
            };
            validate_segment_against_shot(&segment, shot)?;
            let segment = materialize_segment_plan_shot(segment, shot, &source_span_ids)?;
            Ok(vec![segment])
        }
        VideoSegmentPlanValidation::Stored {
            segments,
            source_span_ids,
            expected_aspect_ratio,
        } => validate_stored_video_segment_plan(segments, &source_span_ids, &expected_aspect_ratio),
        VideoSegmentPlanValidation::Edit { segments } => {
            segments.into_iter().map(validate_segment_plan).collect()
        }
        VideoSegmentPlanValidation::AgainstShots { segments, shots } => {
            validate_segment_plan_against_shots(&segments, &shots)?;
            Ok(segments)
        }
    }
}

fn validate_stored_video_segment_plan(
    segments: Vec<VideoSegmentPlan>,
    source_span_ids: &[String],
    expected_aspect_ratio: &str,
) -> Result<Vec<VideoSegmentPlan>, AppError> {
    segments.into_iter().map(|segment| {
        let segment_number = segment.segment_number;
        let aspect_ratio = match &segment.director_constraints {
            Some(director) => director.frame.aspect_ratio().map_err(AppError::InvalidArgument)?,
            None => expected_aspect_ratio.to_string(),
        };
        if segment.aspect_ratio != aspect_ratio {
            return Err(AppError::InvalidArgument(format!(
                "已存视频分段规划 segment_number {segment_number} aspect_ratio 必须等于 {aspect_ratio}，实际为 {}",
                segment.aspect_ratio
            )));
        }
        if !segment.reference_image_ids.is_empty() {
            return Err(AppError::InvalidArgument(format!(
                "已存视频分段规划 segment_number {segment_number} 包含已废弃的 reference_image_ids；片段规划不再绑定具体素材，请删除旧规划并重新生成"
            )));
        }
        let source_span_ids =
            if segment.source_span_ids.is_empty() && segment.director_constraints.is_some() {
                Vec::new()
            } else {
                validate_source_span_ids(
                    segment.source_span_ids.clone(),
                    source_span_ids,
                    &format!("已存视频分段规划 segment_number {}", segment_number),
                )?
            };
        let segment = VideoSegmentPlan {
            source_span_ids,
            ..segment
        };
        validate_segment_plan(segment)
    }).collect()
}

fn parse_video_segment_plan_shot(
    raw: &str,
    shot: &VideoExecutionShotV3,
) -> Result<VideoSegmentPlan, AppError> {
    let VideoSegmentPlanResponse { segments } = parse_strict_json_response(raw, "视频分段规划")?;
    let [segment] = <[_; 1]>::try_from(segments).map_err(|segments| {
        AppError::InvalidArgument(if segments.is_empty() {
            "视频分段规划响应必须包含至少一个 segments 条目".into()
        } else {
            format!(
                "导演镜头 {} 必须对应一个片段，不能重新拆镜头",
                shot.source_shot_id
            )
        })
    })?;
    if segment.source_shot_id != shot.source_shot_id {
        return Err(AppError::InvalidArgument(format!(
            "视频分段规划 segment_number 1 的 source_shot_id {} 不存在，无法推导 source_span_ids",
            segment.source_shot_id
        )));
    }
    Ok(VideoSegmentPlan {
        director_constraints: Some(shot.director_constraints.clone()),
        schema_version: VIDEO_SEGMENT_PLAN_V2.into(),
        segment_number: 1,
        source_shot_id: segment.source_shot_id,
        segment_index_in_shot: 1,
        shot_segment_count: 1,
        covered_beat_ids: segment.covered_beat_ids,
        title: segment.title,
        scene_summary: segment.scene_summary,
        blocking_summary: segment.blocking_summary,
        spatial_anchors: segment.spatial_anchors,
        emotion_action_goals: segment.emotion_action_goals,
        video_intent: segment.video_intent,
        emotional_arc: segment.emotional_arc,
        performance_plan: segment.performance_plan,
        material_coverage: segment.material_coverage,
        transition_to_next: None,
        source_span_ids: Vec::new(),
        duration_secs: shot
            .director_constraints
            .video_duration_secs()
            .map_err(AppError::InvalidArgument)?,
        aspect_ratio: shot
            .director_constraints
            .frame
            .aspect_ratio()
            .map_err(AppError::InvalidArgument)?,
        reference_image_ids: Vec::new(),
    })
}

fn materialize_segment_plan_shot(
    mut segment: VideoSegmentPlan,
    shot: &VideoExecutionShotV3,
    allowed_span_ids: &[String],
) -> Result<VideoSegmentPlan, AppError> {
    let source_span_ids = derive_segment_source_span_ids(shot, &segment.covered_beat_ids);
    segment.source_span_ids = if source_span_ids.is_empty() {
        source_span_ids
    } else {
        validate_source_span_ids(
            source_span_ids,
            allowed_span_ids,
            "视频分段规划 segment_number 1",
        )?
    };
    validate_segment_plan(segment)
}

fn derive_segment_source_span_ids(
    shot: &VideoExecutionShotV3,
    covered_beat_ids: &[String],
) -> Vec<String> {
    if shot.action_beats.is_empty() && covered_beat_ids.is_empty() {
        return shot.source_span_ids.to_vec();
    }
    let covered = covered_beat_ids
        .iter()
        .map(String::as_str)
        .collect::<HashSet<_>>();
    let mut seen = HashSet::new();
    shot.action_beats
        .iter()
        .filter(|beat| covered.contains(beat.beat_id.as_str()))
        .flat_map(|beat| beat.source_span_ids.iter())
        .filter(|id| seen.insert(id.as_str()))
        .cloned()
        .collect()
}

fn validate_source_span_ids(
    ids: Vec<String>,
    allowed_span_ids: &[String],
    context: &str,
) -> Result<Vec<String>, AppError> {
    if ids.is_empty() {
        return Err(AppError::InvalidArgument(format!(
            "{context} source_span_ids 不能为空"
        )));
    }
    let allowed = allowed_span_ids
        .iter()
        .map(String::as_str)
        .collect::<HashSet<_>>();
    let mut seen = HashSet::new();
    let mut normalized = Vec::with_capacity(ids.len());
    for id in &ids {
        let id = id.trim();
        if id.is_empty() {
            return Err(AppError::InvalidArgument(format!(
                "{context} source_span_ids 不能包含空 ID"
            )));
        }
        if !allowed.contains(id) {
            return Err(AppError::InvalidArgument(format!(
                "{context} source_span_ids 包含不在本次输入候选中的 ID：{id}"
            )));
        }
        if !seen.insert(id) {
            return Err(AppError::InvalidArgument(format!(
                "{context} source_span_ids 包含重复 ID：{id}"
            )));
        }
        normalized.push(id.to_string());
    }
    Ok(normalized)
}
pub(crate) mod publication;
