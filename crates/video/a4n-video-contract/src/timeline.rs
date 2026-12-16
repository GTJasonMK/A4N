use a4n_domain::media::GeneratedVideoRecord;
use a4n_domain::video_timeline::{
    TIMELINE_INSERTED_KIND, TIMELINE_NATIVE_KIND, VideoTimelineItemRecord,
};
use a4n_error::AppError;
use serde_json::Value;

use crate::{VideoSegmentGuidanceModeV1, VideoSegmentWorkflowModeV1};

mod inserted;
pub use inserted::VideoInsertedSegmentGenerationOptions;

pub const INSERTED_SEGMENT_SOURCE_PROMPT_TYPE: &str = "inserted_segment";
pub const INSERTED_SEGMENT_WORKFLOW_KIND: &str = "video_inserted_segment";
pub const INSERTED_SEGMENT_CHECKPOINT_KEY: &str = "inserted_segment_draft";
pub const VIDEO_TIMELINE_SCOPE_TABLE: &str = "chapter_video_timeline";

pub fn current_timeline_item_video_id(
    item: &VideoTimelineItemRecord,
    current_video_id: Option<i64>,
    videos: &[GeneratedVideoRecord],
) -> Result<Option<i64>, AppError> {
    let Some(video_id) = current_video_id else {
        return Ok(None);
    };
    let video = videos
        .iter()
        .find(|video| video.id == video_id)
        .ok_or_else(|| AppError::InvalidState {
            current: format!("timeline_selected_video_missing:{video_id}"),
            operation: format!("读取时间线项 {} 的当前视频", item.id),
        })?;
    if video.status != a4n_domain::video_workflow::VIDEO_STATUS_COMPLETED
        || !video_matches_timeline_item(video, item)
    {
        return Err(AppError::InvalidState {
            current: format!("timeline_selected_video_invalid:{video_id}"),
            operation: format!("读取时间线项 {} 的当前视频", item.id),
        });
    }
    Ok(Some(video_id))
}

pub fn video_matches_timeline_item(
    video: &GeneratedVideoRecord,
    item: &VideoTimelineItemRecord,
) -> bool {
    let identity = video
        .metadata_json
        .as_ref()
        .and_then(|metadata| metadata.get("video_execution_identity"));
    match item.item_kind.as_str() {
        TIMELINE_INSERTED_KIND => video.timeline_item_id == Some(item.id),
        TIMELINE_NATIVE_KIND => {
            video.timeline_item_id.is_none()
                && identity
                    .and_then(|identity| identity.get("source_shot_id"))
                    .and_then(Value::as_str)
                    == item.native_source_shot_id.as_deref()
                && identity
                    .and_then(|identity| identity.get("segment_index_in_shot"))
                    .and_then(Value::as_i64)
                    .and_then(|value| i32::try_from(value).ok())
                    == item.native_segment_index_in_shot
        }
        _ => false,
    }
}

pub fn inserted_segment_workflow_mode(
    guidance_mode: VideoSegmentGuidanceModeV1,
) -> Result<VideoSegmentWorkflowModeV1, AppError> {
    match guidance_mode {
        VideoSegmentGuidanceModeV1::Continuity => Ok(VideoSegmentWorkflowModeV1::FirstFrameChain),
        VideoSegmentGuidanceModeV1::Keyframes | VideoSegmentGuidanceModeV1::None => {
            Ok(VideoSegmentWorkflowModeV1::BoundaryFrames)
        }
        VideoSegmentGuidanceModeV1::SystemFrames => Err(AppError::InvalidArgument(
            "插入片段不支持 system_frames 引导".to_string(),
        )),
    }
}

pub fn timeline_revision_conflict(current: i64, expected: i64) -> AppError {
    AppError::InvalidState {
        current: format!("timeline_revision_conflict:current={current}"),
        operation: format!("expected={expected}"),
    }
}
