use std::collections::HashMap;

use a4n_domain::media::GeneratedVideoRecord;
use a4n_error::AppError;

#[derive(Debug, Clone, Default)]
pub(crate) struct VideoTimelineAssemblyOrder {
    pub(crate) display_index_by_item_id: HashMap<i64, i32>,
    pub(crate) native_item_id_by_identity: HashMap<(String, i32), i64>,
}

impl VideoTimelineAssemblyOrder {
    pub(crate) fn display_index_for_video(&self, video: &GeneratedVideoRecord) -> Option<i32> {
        let item_id = match video.timeline_item_id {
            Some(item_id) => item_id,
            None => {
                let identity = video
                    .metadata_json
                    .as_ref()?
                    .get("video_execution_identity")?;
                let source_shot_id = identity.get("source_shot_id")?.as_str()?;
                let segment_index = identity
                    .get("segment_index_in_shot")?
                    .as_i64()
                    .and_then(|value| i32::try_from(value).ok())?;
                self.native_item_id_by_identity
                    .get(&(source_shot_id.to_string(), segment_index))?
                    .to_owned()
            }
        };
        self.display_index_by_item_id.get(&item_id).copied()
    }
}

pub(crate) fn video_timeline_assembly_order_from_snapshot(
    snapshot: &a4n_db::video::VideoTimelineSnapshot,
) -> Result<VideoTimelineAssemblyOrder, AppError> {
    let order =
        a4n_db::video::active_timeline_order(snapshot).map_err(|error| AppError::InvalidState {
            current: error.to_string(),
            operation: "读取成片时间线顺序".to_string(),
        })?;
    let by_id = snapshot
        .items
        .iter()
        .map(|item| (item.id, item))
        .collect::<HashMap<_, _>>();
    let mut result = VideoTimelineAssemblyOrder::default();
    for (index, item_id) in order.into_iter().enumerate() {
        let item = by_id.get(&item_id).ok_or_else(|| AppError::InvalidState {
            current: "timeline_item_missing_from_snapshot".to_string(),
            operation: format!("读取成片时间线项 {item_id}"),
        })?;
        if item.status != a4n_db::video::TIMELINE_ACTIVE_STATUS {
            continue;
        }
        let display_index = i32::try_from(index + 1)
            .map_err(|_| AppError::InvalidArgument("时间线片段数量超出范围".to_string()))?;
        result
            .display_index_by_item_id
            .insert(item_id, display_index);
        if item.item_kind == a4n_db::video::TIMELINE_NATIVE_KIND
            && let (Some(source_shot_id), Some(segment_index_in_shot)) = (
                item.native_source_shot_id.clone(),
                item.native_segment_index_in_shot,
            )
        {
            result
                .native_item_id_by_identity
                .insert((source_shot_id, segment_index_in_shot), item_id);
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use a4n_domain::video_prompt as chapter_video_prompt;
    use a4n_domain::video_timeline::{VideoTimelineItemRecord, VideoTimelineRecord};
    use a4n_video_contract::timeline::current_timeline_item_video_id;
    use chrono::Utc;
    use serde_json::json;

    fn native_item(id: i64, source_shot_id: &str, position: i32) -> VideoTimelineItemRecord {
        let now = Utc::now().naive_utc();
        VideoTimelineItemRecord {
            id,
            timeline_id: 1,
            position: Some(position),
            item_kind: a4n_db::video::TIMELINE_NATIVE_KIND.to_string(),
            status: a4n_db::video::TIMELINE_ACTIVE_STATUS.to_string(),
            native_source_shot_id: Some(source_shot_id.to_string()),
            native_segment_index_in_shot: Some(1),
            insert_plan_prompt_id: None,
            workflow_run_id: None,
            created_at: now,
            updated_at: now,
        }
    }

    fn inserted_item(id: i64) -> VideoTimelineItemRecord {
        let now = Utc::now().naive_utc();
        VideoTimelineItemRecord {
            id,
            timeline_id: 1,
            position: Some(1),
            item_kind: a4n_db::video::TIMELINE_INSERTED_KIND.to_string(),
            status: a4n_db::video::TIMELINE_ACTIVE_STATUS.to_string(),
            native_source_shot_id: None,
            native_segment_index_in_shot: None,
            insert_plan_prompt_id: Some(99),
            workflow_run_id: Some(1),
            created_at: now,
            updated_at: now,
        }
    }

    fn completed_inserted_video(id: i64, timeline_item_id: i64) -> GeneratedVideoRecord {
        let now = Utc::now().naive_utc();
        GeneratedVideoRecord {
            id,
            project_id: 1,
            chapter_id: Some(1),
            video_type: a4n_domain::video_workflow::VIDEO_TYPE_CHAPTER.to_string(),
            workflow_mode: Some("boundary_frames".to_string()),
            file_path: Some(format!("{id}.mp4")),
            thumbnail_path: None,
            prompt: "prompt".to_string(),
            negative_prompt: None,
            model: "test".to_string(),
            width: 1920,
            height: 1080,
            duration_secs: 6.0,
            fps: 24,
            file_size: None,
            source_video_id: None,
            source_image_id: None,
            status: "completed".to_string(),
            provider_job_id: None,
            error_message: None,
            timeline_item_id: Some(timeline_item_id),
            metadata_json: None,
            is_favorite: false,
            created_at: now,
            updated_at: now,
        }
    }

    fn snapshot() -> a4n_db::video::VideoTimelineSnapshot {
        let now = Utc::now().naive_utc();
        a4n_db::video::VideoTimelineSnapshot {
            timeline: VideoTimelineRecord {
                id: 1,
                project_id: 1,
                chapter_id: 1,
                workflow_mode: chapter_video_prompt::WORKFLOW_MODE_SHARED_SEGMENT_PLAN.to_string(),
                revision: 1,
                created_at: now,
                updated_at: now,
            },
            items: vec![native_item(1, "shot-a", 1), native_item(2, "shot-b", 2)],
        }
    }

    #[test]
    fn assembly_order_excludes_items_that_need_reanchoring() {
        let mut snapshot = snapshot();
        snapshot.items[1].position = Some(3);
        let now = Utc::now().naive_utc();
        snapshot.items.push(VideoTimelineItemRecord {
            id: 9,
            timeline_id: 1,
            position: Some(2),
            item_kind: a4n_db::video::TIMELINE_INSERTED_KIND.to_string(),
            status: a4n_db::video::TIMELINE_NEEDS_REANCHOR_STATUS.to_string(),
            native_source_shot_id: None,
            native_segment_index_in_shot: None,
            insert_plan_prompt_id: Some(99),
            workflow_run_id: Some(9),
            created_at: now,
            updated_at: now,
        });

        let order = video_timeline_assembly_order_from_snapshot(&snapshot).unwrap();

        assert_eq!(order.display_index_by_item_id.get(&1), Some(&1));
        assert!(!order.display_index_by_item_id.contains_key(&9));
        assert_eq!(order.display_index_by_item_id.get(&2), Some(&3));
    }

    #[test]
    fn assembly_order_resolves_inserted_and_native_video_identity() {
        let mut snapshot = snapshot();
        snapshot.items[1].position = Some(3);
        let mut item = inserted_item(9);
        item.position = Some(2);
        snapshot.items.insert(1, item);
        let order = video_timeline_assembly_order_from_snapshot(&snapshot).unwrap();
        let inserted = completed_inserted_video(3, 9);
        let mut native = completed_inserted_video(4, 99);
        native.timeline_item_id = None;
        native.metadata_json = Some(json!({
            "video_execution_identity": {
                "source_shot_id": "shot-b",
                "segment_index_in_shot": 1,
            },
        }));

        assert_eq!(order.display_index_for_video(&inserted), Some(2));
        assert_eq!(order.display_index_for_video(&native), Some(3));
    }

    #[test]
    fn inserted_current_video_uses_the_timeline_item_foreign_key() {
        let item = inserted_item(8);
        let videos = [
            completed_inserted_video(3, 8),
            completed_inserted_video(2, 8),
        ];
        assert_eq!(
            current_timeline_item_video_id(&item, Some(2), &videos).unwrap(),
            Some(2)
        );
        assert_eq!(
            current_timeline_item_video_id(&item, None, &videos).unwrap(),
            None
        );

        let mut invalid = completed_inserted_video(4, 8);
        invalid.timeline_item_id = Some(9);
        assert!(current_timeline_item_video_id(&item, Some(4), &[invalid]).is_err());
    }

    #[test]
    fn native_current_video_uses_stable_source_identity() {
        let item = native_item(8, "shot-a", 1);
        let mut video = completed_inserted_video(3, 99);
        video.metadata_json = Some(json!({
            "video_execution_identity": {
                "source_shot_id": "shot-a",
                "segment_index_in_shot": 1,
            },
        }));
        assert!(current_timeline_item_video_id(&item, Some(3), &[video.clone()]).is_err());
        video.timeline_item_id = None;

        assert_eq!(
            current_timeline_item_video_id(&item, Some(3), &[video]).unwrap(),
            Some(3)
        );
    }
}
