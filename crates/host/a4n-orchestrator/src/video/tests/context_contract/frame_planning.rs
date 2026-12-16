#[test]
fn frame_prompt_builders_require_sectioned_image_prompt_text() {
    let segment_plan =
        json!({"segments": [{"segment_number": 1, "scene_summary": "角色推门进入暗室。"}]});
    let available_assets = json!([]);
    let reference_ids = json!([]);
    let engine = prompt_engine();

    let single_frame_prompt = frame_prompt_context!(
        &engine,
        &segment_plan,
        &available_assets,
        "电影感写实",
        PromptOutputLanguage::ZhCn,
        "16:9",
        &reference_ids,
    )
    .render(FramePromptMode::Boundary {
        current_frame: Cow::Borrowed(&json!({
            "frame_number": 2,
            "expected_segment_numbers": [1, 2],
            "required_duration_secs": 5,
            "required_aspect_ratio": "16:9",
            "previous_frame": {
                "scene_summary": "角色在门外",
                "blocking_state": {"position": "门外"},
                "lighting_state": {"key_light": "月光"},
                "frame_prompt": "角色站在门外。"
            }
        })),
    })
    .expect("single boundary frame prompt builder should render");
    assert!(single_frame_prompt.contains("【参考图约束】"));
    assert!(single_frame_prompt.contains("【构图光线风格】"));
    let payload: Value = serde_json::from_str(
        a4n_prompt::request::json_user_message_payload(&single_frame_prompt).unwrap(),
    )
    .unwrap();
    assert!(
        payload["constraints"]["boundary_continuity_rule"]
            .as_str()
            .is_some_and(|rule| !rule.is_empty())
    );
    assert!(single_frame_prompt.contains("constraints.reference_slots"));
    assert_eq!(payload["constraints"]["reference_slots"], json!([]));
    assert!(
        payload["constraints"]["reference_slot_order_rule"]
            .as_str()
            .is_some_and(|rule| !rule.is_empty())
    );
    assert!(single_frame_prompt.contains("required_frame_count"));
    assert!(single_frame_prompt.contains("focused_chapter_video_segment_plan"));
    assert!(!single_frame_prompt.contains("completed_chapter_video_frame_prompts"));
    assert!(single_frame_prompt.contains("current_frame"));
    assert_eq!(payload["output_contract"]["required_frame_count"], 1);
    assert_eq!(payload["output_contract"]["required_frame_number"], 2);
    assert_eq!(
        payload["output_contract"]["required_segment_numbers"],
        json!([1, 2])
    );
    assert!(single_frame_prompt.contains("previous_frame"));
    assert!(!single_frame_prompt.contains("style_template_verbatim"));
    assert!(single_frame_prompt.contains("constraints.style"));
    assert!(!single_frame_prompt.contains("frame_number_rule"));
    assert!(!single_frame_prompt.contains("visual_prompt_sections"));
    assert!(!single_frame_prompt.contains("motion_prompt_sections"));
    assert_eq!(
        single_frame_prompt
            .matches(PromptOutputLanguage::ZhCn.instruction())
            .count(),
        1
    );
    assert!(single_frame_prompt.contains("frame_prompt 至少 80 个字符"));
    assert!(single_frame_prompt.contains("negative_prompt 至少 20 个字符"));

    let initial_frame_prompt = frame_prompt_context!(
        &engine,
        &segment_plan,
        &available_assets,
        "电影感写实",
        PromptOutputLanguage::ZhCn,
        "16:9",
        &reference_ids,
    )
    .render(FramePromptMode::FirstFrame)
    .expect("initial first-frame prompt builder should render");
    assert!(initial_frame_prompt.contains("【参考图约束】"));
    assert!(initial_frame_prompt.contains("【一致性与避免项】"));
    assert!(!initial_frame_prompt.contains("style_template_verbatim"));
    assert!(initial_frame_prompt.contains("电影感写实"));
    assert!(initial_frame_prompt.contains("constraints.style"));
}

#[test]
fn planning_prompt_builders_include_safe_visual_rewrite_rule() {
    let engine = prompt_engine();
    let context = super::super::prompts::context::VideoPlanningPromptContext {
        preparation: test_video_preparation(),
        prompt_renderer: &engine,
        project_id: PROMPT_PROJECT_ID,
        chapter_summary: None,
        style: "电影感写实",
    };
    let current_shot = crate::video::tests::test_video_execution_shot(5);
    let segment_prompt =
        super::super::prompts::context::build_segment_plan_for_shot_user(context, &current_shot)
            .expect("segment plan prompt builder should render");
    assert!(segment_prompt.contains("safe_visual_rewrite_rule"));
    let payload: Value = serde_json::from_str(
        a4n_prompt::request::json_user_message_payload(&segment_prompt).unwrap(),
    )
    .unwrap();
    assert!(
        payload["constraints"]["safe_visual_rewrite_rule"]
            .as_str()
            .is_some_and(|rule| !rule.is_empty())
    );
    let expected = serde_json::to_value(current_shot).unwrap();
    for field in [
        "source_shot_id",
        "blocking_start",
        "blocking_end",
        "start_state",
        "end_state",
        "narrative_purpose",
    ] {
        assert_eq!(payload["current_shot"][field], expected[field], "{field}");
    }
    assert_eq!(
        payload["current_shot"]["action_beats"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        payload["current_shot"]["action_beats"][1]["beat_id"],
        "beat-2"
    );
    assert!(payload["current_shot"].get("source_span_ids").is_none());
}
