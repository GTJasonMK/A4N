use super::*;
use a4n_domain::video_timeline::VideoTimelineRecord;
use chrono::Utc;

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

fn inserted_fingerprint(
    guidance_mode: VideoSegmentGuidanceModeV1,
) -> InsertedSegmentWorkflowFingerprint {
    InsertedSegmentWorkflowFingerprint {
        schema_version: 1,
        workflow_kind: INSERTED_SEGMENT_WORKFLOW_KIND.to_string(),
        project_id: 1,
        chapter_id: 1,
        source_content_sha256: "source".to_string(),
        context_sha256: "context".to_string(),
        timeline_id: 1,
        timeline_revision: 1,
        gap: VideoTimelineGap {
            previous_item_id: Some(1),
            next_item_id: Some(2),
        },
        payload: InsertedSegmentPayload {
            user_prompt: "反应镜头".to_string(),
            style: "电影感".to_string(),
            prompt_output_language: "zh_cn".to_string(),
            constraints: InsertedSegmentConstraints {
                selected_duration_secs: 6,
                duration_secs_options: vec![6],
                aspect_ratio: "16:9".to_string(),
                guidance_mode,
                continuity_source_video_id: Some(9),
                reference_image_ids: vec![21],
            },
        },
    }
}

#[test]
fn inserted_recipe_routes_the_single_reference_source_by_guidance_mode() {
    let keyframes = inserted_segment_recipe(
        &inserted_fingerprint(VideoSegmentGuidanceModeV1::Keyframes),
        2,
        PromptOutputLanguage::ZhCn,
    )
    .unwrap();
    assert!(keyframes.reference_image_ids.is_empty());
    assert_eq!(keyframes.guidance_reference_image_ids, vec![21]);
    assert_eq!(keyframes.continuity_source_video_id, None);

    let continuity = inserted_segment_recipe(
        &inserted_fingerprint(VideoSegmentGuidanceModeV1::Continuity),
        2,
        PromptOutputLanguage::ZhCn,
    )
    .unwrap();
    assert_eq!(continuity.reference_image_ids, vec![21]);
    assert!(continuity.guidance_reference_image_ids.is_empty());
    assert_eq!(continuity.continuity_source_video_id, Some(9));
}

#[test]
fn existing_draft_fingerprint_is_serialized_unchanged() {
    let stored = json!({
        "schema_version": 1,
        "workflow_kind": "video_inserted_segment",
        "project_id": 11,
        "chapter_id": 23,
        "source_content_sha256": "source",
        "context_sha256": "neighbors",
        "timeline_id": 41,
        "timeline_revision": 2,
        "gap": {"previous_item_id": null, "next_item_id": 5},
        "payload": {
            "user_prompt": "停顿",
            "style": "电影感",
            "prompt_output_language": "zh_cn",
            "constraints": {
                "selected_duration_secs": 6,
                "duration_secs_options": [4, 6],
                "aspect_ratio": "16:9",
                "guidance_mode": "none",
                "continuity_source_video_id": null,
                "reference_image_ids": [],
            },
        },
    });
    let fingerprint: InsertedSegmentWorkflowFingerprint =
        serde_json::from_value(stored.clone()).unwrap();
    assert_eq!(
        serde_json::to_value(fingerprint).unwrap().to_string(),
        stored.to_string()
    );
}

#[test]
fn inserted_recipe_rejects_system_frame_guidance() {
    assert!(
        inserted_segment_recipe(
            &inserted_fingerprint(VideoSegmentGuidanceModeV1::SystemFrames),
            2,
            PromptOutputLanguage::ZhCn,
        )
        .is_err()
    );
}

#[test]
fn native_reconcile_detects_order_changes_even_when_identity_fields_match() {
    let matching = vec![
        NativeVideoTimelineKey::new("shot-a", 1).unwrap(),
        NativeVideoTimelineKey::new("shot-b", 1).unwrap(),
    ];
    let reordered = vec![matching[1].clone(), matching[0].clone()];

    assert!(!native_timeline_needs_reconcile(&snapshot(), &matching).unwrap());
    assert!(native_timeline_needs_reconcile(&snapshot(), &reordered).unwrap());
}

#[test]
fn reanchor_item_cannot_be_used_as_a_new_insert_anchor() {
    let mut item = inserted_item(8);
    item.status = a4n_db::video::TIMELINE_NEEDS_REANCHOR_STATUS.to_string();

    assert!(timeline_item_context(Some(8), &[item], &[], &[], &[], &[], &[]).is_err());
}
