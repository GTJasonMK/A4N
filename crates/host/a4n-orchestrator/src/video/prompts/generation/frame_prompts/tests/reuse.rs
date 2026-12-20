use super::*;
use a4n_video_host_contract::prompt_context::{
    PromptGenerationContextForWorkflow, prompt_resume_context_matches,
};
use a4n_video_host_contract::{
    preparation::VideoPromptMaterialSource, segment_plan::GenerateVideoSegmentPlanInput,
};
use a4n_video_record_worker::reusable_segment_plan_from_row;

fn reuse_input() -> GenerateVideoSegmentPlanInput<'static> {
    let projection = shooting_script_projection();
    let mut shooting_script = crate::video::tests::test_chapter_shooting_script("source");
    shooting_script.scenes.clear();
    GenerateVideoSegmentPlanInput {
        project_id: 2,
        chapter_id: 1,
        workflow_run_id: 1,
        style: "测试风格".into(),
        prompt_output_language: "zh_cn".into(),
        duration_secs: 5,
        aspect_ratio: "16:9".into(),
        source_metadata: std::borrow::Cow::Owned(json!({"content_sha256": "current-source"})),
        source: VideoPromptMaterialSource {
            content: "s1".into(),
            summary: None,
            analysis: None,
        },
        variables: Default::default(),
        reference_image_ids: Default::default(),
        video_library_image_ids: Default::default(),
        shooting_script_identity: std::borrow::Cow::Owned(projection.shooting_script_identity),
        shooting_script: std::borrow::Cow::Owned(shooting_script),
        source_shot_order: vec!["shot-1".into()].into(),
        source_complete: true,
        regenerate_existing: false,
        target_narrative_unit_index: None,
    }
}

#[test]
fn resume_uses_edited_metadata_instead_of_display_prompt_json() {
    let mut row = segment_plan_row(14, Some("current-source"));
    row.visual_prompt = "旧显示文本，不是可执行规划".into();
    let metadata = row.metadata_json.as_mut().unwrap();
    metadata["segments"][0]["scene_summary"] = json!("作者手工修改后的场景");
    let segments: Vec<VideoSegmentPlan> =
        serde_json::from_value(metadata["segments"].clone()).unwrap();
    let projection = shooting_script_projection();
    metadata["video_execution_identity"] =
        video_execution_chain_identity(&projection, &segments, "测试风格", 5, "16:9").unwrap();
    let reused = reusable_segment_plan_from_row(&row, &reuse_input(), &["s1".into()])
        .unwrap()
        .unwrap();
    assert_eq!(
        reused.fields.metadata_json.as_ref().unwrap()["segments"][0]["scene_summary"],
        "作者手工修改后的场景"
    );
    assert!(reused.fields.visual_prompt.contains("作者手工修改后的场景"));
}

#[test]
fn partial_segment_plan_is_validated_without_being_treated_as_complete() {
    let mut row = segment_plan_row(14, Some("current-source"));
    row.metadata_json.as_mut().unwrap()["plan_complete"] = json!(false);
    let validate = |row: &ChapterVideoPromptRecord| {
        reusable_segment_plan_from_row(row, &reuse_input(), &["s1".into()])
    };
    assert!(validate(&row).unwrap().is_none());
    row.metadata_json.as_mut().unwrap()["source"]["content_sha256"] = json!("changed");
    assert!(validate(&row).is_err());
}

#[test]
fn whole_plan_reuse_requires_current_shot_sources() {
    let row = segment_plan_row(14, Some("current-source"));
    let mut input = reuse_input();
    input.source_complete = false;
    assert!(
        reusable_segment_plan_from_row(&row, &input, &["s1".into()])
            .unwrap()
            .is_none()
    );
    input.source_complete = true;
    input
        .shooting_script_identity
        .to_mut()
        .shot_fingerprints
        .insert("shot-1".into(), "changed".into());
    assert!(
        reusable_segment_plan_from_row(&row, &input, &["s1".into()])
            .unwrap()
            .is_none()
    );
}

#[test]
fn whole_plan_reuse_requires_all_source_shots() {
    let row = segment_plan_row(14, Some("current-source"));
    let mut input = reuse_input();
    input.shooting_script =
        std::borrow::Cow::Owned(crate::video::tests::test_chapter_shooting_script("s1"));
    assert!(
        input
            .shooting_script
            .scenes
            .iter()
            .flat_map(|scene| &scene.shots)
            .any(|shot| shot.shot_id == "shot-2")
    );
    assert!(
        reusable_segment_plan_from_row(&row, &input, &["s1".into()])
            .unwrap()
            .is_none()
    );
}

#[test]
fn execution_rejects_segment_plan_identity_without_stable_segment_identities() {
    let segment_plan = vec![segment(1)];
    let valid_identity = video_execution_chain_identity(
        &shooting_script_projection(),
        &segment_plan,
        "cinematic",
        5,
        "16:9",
    )
    .unwrap();
    let validate = a4n_video_contract::validate_video_segment_plan_identity;
    validate(&valid_identity, &segment_plan).unwrap();
    let mut forged = valid_identity.clone();
    forged["segment_identities"][0]["segment_sha256"] = json!("wrong-content");
    assert!(validate(&forged, &segment_plan).is_err());
    let mut edited_segments = segment_plan.clone();
    edited_segments[0].scene_summary = "已经手工修改".into();
    assert!(validate(&valid_identity, &edited_segments).is_err());
    let mut stale_identity = valid_identity;
    stale_identity
        .as_object_mut()
        .unwrap()
        .remove("segment_identities");
    assert!(
        validate(&stale_identity, &segment_plan)
            .unwrap_err()
            .to_string()
            .contains("执行身份不完整")
    );
}

#[test]
fn prompt_resume_requires_matching_nonempty_source_hashes() {
    let row = segment_plan_row(15, None);
    assert!(!prompt_resume_context_matches(
        &row,
        &json!({}),
        "测试风格",
        "16:9"
    ));
    let row = segment_plan_row(15, Some("same-source"));
    for source in [
        json!({}),
        json!({"content_sha256": " "}),
        json!({"content_sha256": "different"}),
    ] {
        assert!(!prompt_resume_context_matches(
            &row,
            &source,
            "测试风格",
            "16:9"
        ));
    }
    assert!(prompt_resume_context_matches(
        &row,
        &json!({"content_sha256": "same-source"}),
        "测试风格",
        "16:9"
    ));
}

#[test]
fn segment_plan_reuse_requires_saved_source_hash() {
    let row = segment_plan_row(11, None);
    let err = match reusable_segment_plan_from_row(&row, &reuse_input(), &["s1".into()]) {
        Ok(_) => panic!("segment plan without source hash must not be silently reused"),
        Err(err) => err,
    };

    assert!(
        err.to_string()
            .contains("metadata_json 缺少 source.content_sha256")
    );
}

#[test]
fn segment_plan_reuse_requires_metadata_json() {
    let mut row = segment_plan_row(13, Some("current-source"));
    row.metadata_json = None;
    let err = match reusable_segment_plan_from_row(&row, &reuse_input(), &["s1".into()]) {
        Ok(_) => panic!("segment plan without metadata_json must not be silently reused"),
        Err(err) => err,
    };

    assert!(err.to_string().contains("缺少 metadata_json"));
}

#[test]
fn segment_plan_reuse_rejects_source_mismatch() {
    let row = segment_plan_row(12, Some("old-source"));
    let err = match reusable_segment_plan_from_row(&row, &reuse_input(), &["s1".into()]) {
        Ok(_) => panic!("segment plan from another source must not be reused"),
        Err(err) => err,
    };

    assert!(err.to_string().contains("来源内容与当前请求不一致"));
}

#[test]
fn image_lookup_context_ignores_generation_asset_fingerprint() {
    let source_metadata = json!({
        "content_sha256": "same-source"
    });
    let mut row = row_for_boundary_frame(45, frame(1, vec![3]));
    row.metadata_json = Some(json!({
        "contract_version": BOUNDARY_FRAME_PROMPT_CONTRACT_VERSION,
        "boundary_frame": frame(1, vec![3]),
        "source_prompt_type": "frame_segment_plan",
        "source": {
            "content_sha256": "same-source"
        },
        "generation_asset_fingerprint": {
            "schema_version": 1,
            "reference_image_ids": [3],
            "video_library_image_ids": [],
            "available_assets_sha256": "old-assets"
        },
        "prompt_output_language": "zh_cn"
    }));
    let segment = segment(1);
    let recipe = a4n_video_contract::default_video_segment_recipes(
        std::slice::from_ref(&segment),
        "测试风格",
        "zh_cn",
    )
    .unwrap()
    .remove(0);
    let execution_identity = a4n_video_contract::video_segment_frame_execution_identity(
        video_execution_chain_identity(
            &shooting_script_projection(),
            std::slice::from_ref(&segment),
            "测试风格",
            5,
            "16:9",
        )
        .unwrap(),
        44,
        &recipe,
        (&segment.source_shot_id, segment.segment_index_in_shot),
    )
    .unwrap();
    row.metadata_json
        .as_mut()
        .expect("frame metadata")
        .as_object_mut()
        .expect("frame metadata object")
        .insert(
            "video_execution_identity".to_string(),
            execution_identity.clone(),
        );

    assert!(
        PromptGenerationContextForWorkflow {
            expected_workflow_mode: PromptWorkflowMode::BoundaryFrames.as_str(),
            prompt_type: "frame_prompt",
            source_metadata: &source_metadata,
            style: "测试风格",
            aspect_ratio: "16:9",
            video_execution_identity: &execution_identity,
            source_prompt_type: Some("frame_segment_plan"),
            reference_ids: &json!([3]),
            generation_asset_fingerprint: Some(&json!({"available_assets_sha256": "new-assets"})),
            prompt_output_language: PromptOutputLanguage::ZhCn,
        }
        .matches_frame_image_source(&row)
    );
}
