use super::*;
use crate::video::prompts::context::test_video_preparation;
use a4n_video_host_contract::prompt_context::{
    PromptGenerationContextForWorkflow, prompt_resume_context_matches,
};

#[tokio::test]
async fn resume_uses_edited_metadata_instead_of_display_prompt_json() {
    let mut row = segment_plan_row(14, Some("current-source"));
    row.visual_prompt = "旧显示文本，不是可执行规划".into();
    let metadata = row.metadata_json.as_mut().unwrap();
    metadata["segments"][0]["scene_summary"] = json!("作者手工修改后的场景");
    let segments: Vec<VideoSegmentPlan> =
        serde_json::from_value(metadata["segments"].clone()).unwrap();
    let projection = shooting_script_projection();
    metadata["video_execution_identity"] =
        video_execution_chain_identity(&projection, &segments, "测试风格", 5, "16:9").unwrap();
    let source_metadata = json!({"content_sha256": "current-source"});
    let source_spans = vec![source_span("s1", 1)];
    let reused = reusable_segment_plan_from_row(
        test_video_preparation(),
        ReusableSegmentPlanFromRowInput {
            row,
            source_metadata: &source_metadata,
            source_spans: &source_spans,
            style: "测试风格",
            duration_secs: 5,
            aspect_ratio: "16:9",
            shooting_script_projection: &projection,
            contract_version: FRAME_SEGMENT_PLAN_CONTRACT_VERSION,
            context: "视频片段规划",
            draft_workflow_mode: PromptWorkflowMode::SharedSegmentPlan,
            draft_prompt_type: "frame_segment_plan",
            draft_title: "视频片段规划",
        },
    )
    .await
    .unwrap();
    assert!(reused.plan_complete);
}

#[tokio::test]
async fn partial_segment_plan_is_validated_without_being_treated_as_complete() {
    let mut row = segment_plan_row(14, Some("current-source"));
    row.metadata_json.as_mut().unwrap()["plan_complete"] = json!(false);
    let source_metadata = json!({"content_sha256": "current-source"});
    let source_spans = vec![source_span("s1", 1)];
    let projection = shooting_script_projection();
    let validate = |row| {
        reusable_segment_plan_from_row(
            test_video_preparation(),
            ReusableSegmentPlanFromRowInput {
                row,
                source_metadata: &source_metadata,
                source_spans: &source_spans,
                style: "测试风格",
                duration_secs: 5,
                aspect_ratio: "16:9",
                shooting_script_projection: &projection,
                contract_version: FRAME_SEGMENT_PLAN_CONTRACT_VERSION,
                context: "视频片段规划",
                draft_workflow_mode: PromptWorkflowMode::SharedSegmentPlan,
                draft_prompt_type: "frame_segment_plan",
                draft_title: "视频片段规划",
            },
        )
    };
    assert!(!validate(row.clone()).await.unwrap().plan_complete);
    row.metadata_json.as_mut().unwrap()["source"]["content_sha256"] = json!("changed");
    assert!(validate(row).await.is_err());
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

#[tokio::test]
async fn segment_plan_reuse_requires_saved_source_hash() {
    let row = segment_plan_row(11, None);
    let source_metadata = json!({ "content_sha256": "current-source" });
    let source_spans = vec![source_span("s1", 1)];
    let projection = shooting_script_projection();

    let err = match reusable_segment_plan_from_row(
        test_video_preparation(),
        ReusableSegmentPlanFromRowInput {
            row,
            source_metadata: &source_metadata,
            source_spans: &source_spans,
            style: "测试风格",
            duration_secs: 5,
            aspect_ratio: "16:9",
            shooting_script_projection: &projection,
            contract_version: FRAME_SEGMENT_PLAN_CONTRACT_VERSION,
            context: "视频片段规划",
            draft_workflow_mode: PromptWorkflowMode::BoundaryFrames,
            draft_prompt_type: "frame_segment_plan",
            draft_title: "视频片段规划",
        },
    )
    .await
    {
        Ok(_) => panic!("segment plan without source hash must not be silently reused"),
        Err(err) => err,
    };

    assert!(
        err.to_string()
            .contains("metadata_json 缺少 source.content_sha256")
    );
}

#[tokio::test]
async fn segment_plan_reuse_requires_metadata_json() {
    let mut row = segment_plan_row(13, Some("current-source"));
    row.metadata_json = None;
    let source_metadata = json!({ "content_sha256": "current-source" });
    let source_spans = vec![source_span("s1", 1)];
    let projection = shooting_script_projection();

    let err = match reusable_segment_plan_from_row(
        test_video_preparation(),
        ReusableSegmentPlanFromRowInput {
            row,
            source_metadata: &source_metadata,
            source_spans: &source_spans,
            style: "测试风格",
            duration_secs: 5,
            aspect_ratio: "16:9",
            shooting_script_projection: &projection,
            contract_version: FRAME_SEGMENT_PLAN_CONTRACT_VERSION,
            context: "视频片段规划",
            draft_workflow_mode: PromptWorkflowMode::BoundaryFrames,
            draft_prompt_type: "frame_segment_plan",
            draft_title: "视频片段规划",
        },
    )
    .await
    {
        Ok(_) => panic!("segment plan without metadata_json must not be silently reused"),
        Err(err) => err,
    };

    assert!(err.to_string().contains("缺少 metadata_json"));
}

#[tokio::test]
async fn segment_plan_reuse_rejects_source_mismatch() {
    let row = segment_plan_row(12, Some("old-source"));
    let source_metadata = json!({ "content_sha256": "current-source" });
    let source_spans = vec![source_span("s1", 1)];
    let projection = shooting_script_projection();

    let err = match reusable_segment_plan_from_row(
        test_video_preparation(),
        ReusableSegmentPlanFromRowInput {
            row,
            source_metadata: &source_metadata,
            source_spans: &source_spans,
            style: "测试风格",
            duration_secs: 5,
            aspect_ratio: "16:9",
            shooting_script_projection: &projection,
            contract_version: FRAME_SEGMENT_PLAN_CONTRACT_VERSION,
            context: "视频片段规划",
            draft_workflow_mode: PromptWorkflowMode::BoundaryFrames,
            draft_prompt_type: "frame_segment_plan",
            draft_title: "视频片段规划",
        },
    )
    .await
    {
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
