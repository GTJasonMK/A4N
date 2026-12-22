use super::*;
use serde_json::json;

fn assembly_video(id: i64, shot_number: i32, file_path: Option<&str>) -> GeneratedVideoRecord {
    let now = chrono::Utc::now().naive_utc();
    GeneratedVideoRecord {
        id,
        project_id: 1,
        chapter_id: Some(2),
        video_type: a4n_domain::video_workflow::VIDEO_TYPE_CHAPTER.to_string(),
        workflow_mode: Some("first_frame_chain".to_string()),
        file_path: file_path.map(str::to_string),
        thumbnail_path: None,
        prompt: format!("片段 {shot_number}"),
        negative_prompt: None,
        model: "test".to_string(),
        width: 1280,
        height: 720,
        duration_secs: 6.0,
        fps: 24,
        file_size: Some(1),
        source_video_id: None,
        source_image_id: None,
        status: "completed".to_string(),
        provider_job_id: None,
        error_message: None,
        timeline_item_id: None,
        metadata_json: Some(json!({ "shot_number": shot_number })),
        is_favorite: false,
        created_at: now,
        updated_at: now,
    }
}

#[test]
fn assembly_uses_available_videos_without_requiring_every_segment() {
    let mut first = assembly_video(1, 1, Some("one.mp4"));
    first.width = 1281;
    first.height = 721;
    first.fps = 25;
    let rows = [
        assembly_video(3, 3, Some("three.mp4")),
        assembly_video(2, 2, None),
        first,
    ];

    let clips = assembly_clip_records_from_rows(&rows, 1, 2, "first_frame_chain", None, None)
        .expect("已有有效视频应可直接组装");

    assert_eq!(
        clips.iter().map(|clip| clip.video_id).collect::<Vec<_>>(),
        [1, 3]
    );
    assert_eq!(
        assembly_clip_media_properties(&clips).unwrap(),
        (1282, 722, 25, 12.0)
    );
}

#[test]
fn mixed_assembly_combines_timeline_videos_with_external_assembly_insert() {
    let mut native = assembly_video(1, 1, Some("native.mp4"));
    native.workflow_mode = Some(WORKFLOW_MODE_MIXED.to_string());
    native.metadata_json = Some(json!({
        "video_execution_identity": {
            "source_shot_id": "shot-a",
            "segment_index_in_shot": 1,
        },
    }));

    let mut inserted = assembly_video(2, 2, Some("timeline-insert.mp4"));
    inserted.workflow_mode = Some(WORKFLOW_MODE_MIXED.to_string());
    inserted.timeline_item_id = Some(102);
    inserted.metadata_json = Some(json!({}));

    let mut external_insert = assembly_video(3, 1, Some("external-insert.mp4"));
    external_insert.video_type = a4n_domain::video_workflow::VIDEO_TYPE_ASSEMBLY_INSERT.to_string();
    external_insert.workflow_mode = Some(WORKFLOW_MODE_MIXED.to_string());
    external_insert.metadata_json = Some(json!({
        "assembly_insert": {
            "sort_order": 1500.0,
            "insert_after_video_id": 1,
            "insert_after_shot_number": 1,
        },
    }));

    let timeline_order = VideoTimelineAssemblyOrder {
        display_index_by_item_id: HashMap::from([(101, 1), (102, 2)]),
        native_item_id_by_identity: HashMap::from([(("shot-a".to_string(), 1), 101)]),
    };
    let adopted_video_ids = HashSet::from([1, 2]);

    let clips = assembly_clip_records_from_rows(
        &[inserted, external_insert, native],
        1,
        2,
        WORKFLOW_MODE_MIXED,
        Some(&adopted_video_ids),
        Some(&timeline_order),
    )
    .expect("时间线视频与外部 assembly_insert 应能共同组装");

    assert_eq!(
        clips
            .iter()
            .map(|clip| (clip.video_id, clip.shot_number, clip.sort_order))
            .collect::<Vec<_>>(),
        [(1, 1, 1000.0), (3, 1, 1500.0), (2, 2, 2000.0)]
    );
}

#[test]
fn mixed_assembly_does_not_fall_back_when_timeline_exists_but_is_empty() {
    let mut native = assembly_video(1, 1, Some("native.mp4"));
    native.workflow_mode = Some(WORKFLOW_MODE_MIXED.to_string());
    let adopted_video_ids = HashSet::from([1]);

    let error = assembly_clip_records_from_rows(
        &[native],
        1,
        2,
        WORKFLOW_MODE_MIXED,
        Some(&adopted_video_ids),
        Some(&VideoTimelineAssemblyOrder::default()),
    )
    .unwrap_err();

    assert!(error.to_string().contains("不属于当前章节视频时间线"));
}
