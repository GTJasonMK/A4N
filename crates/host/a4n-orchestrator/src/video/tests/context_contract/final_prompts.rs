#[test]
fn video_prompt_builders_require_sectioned_api_prompt_text() {
    let current_segment = json!({"segment_number": 1, "duration_secs": 10});
    let segment_plan = json!({"segments": [current_segment.clone()]});
    let available_assets = json!([]);
    let reference_ids = json!([]);
    let engine = prompt_engine();

    let boundary_prompt = final_video_context!(
        &engine,
        &segment_plan,
        &json!({"frames": []}),
        &current_segment,
        None,
        &available_assets,
        "风格模板：京阿尼动画风格",
        PromptOutputLanguage::ZhCn,
        10,
        "16:9",
        &reference_ids,
    )
    .render(FinalPromptMode::Boundary)
    .expect("boundary prompt builder should render");
    assert!(boundary_prompt.contains("[主体定义与素材绑定]"));
    assert!(boundary_prompt.contains("[镜头分镜]"));
    assert!(boundary_prompt.contains("[对白与表演]"));
    assert!(boundary_prompt.contains("风格模板：京阿尼动画风格"));
    assert!(boundary_prompt.contains("不要配背景音乐"));
    assert_eq!(
        boundary_prompt
            .matches(PromptOutputLanguage::ZhCn.instruction())
            .count(),
        1
    );
    assert!(!boundary_prompt.contains("frame_prompt_sections"));
    assert!(boundary_prompt.contains("visual_prompt 至少 100 个字符"));
    assert!(boundary_prompt.contains("motion_prompt 至少 60 个字符"));

    let first_frame_prompt = final_video_context!(
        &engine,
        &segment_plan,
        &json!({"frames": []}),
        &current_segment,
        None,
        &available_assets,
        "风格模板：京阿尼动画风格",
        PromptOutputLanguage::ZhCn,
        10,
        "16:9",
        &reference_ids,
    )
    .render(FinalPromptMode::FirstFrame)
    .expect("first-frame prompt builder should render");
    assert!(first_frame_prompt.contains("\"input_frame_rule\""));
    assert!(first_frame_prompt.contains("\"input_frame_usage\""));
    assert!(first_frame_prompt.contains("current_segment_end_state"));
    assert!(first_frame_prompt.contains("[镜头分镜]"));
    assert!(first_frame_prompt.contains("风格模板：京阿尼动画风格"));
    assert!(first_frame_prompt.contains("不要配背景音乐"));
}

#[test]
fn video_prompt_builders_share_final_prompt_contract() {
    let current_segment = json!({
        "segment_number": 1,
        "duration_secs": 10,
        "source_span_ids": ["ch1:s1:f1"]
    });
    let segment_plan = json!({"segments": [current_segment.clone()]});
    let available_assets = json!([]);
    let reference_ids = json!([]);
    let engine = prompt_engine();

    let boundary_prompt = final_video_context!(
        &engine,
        &segment_plan,
        &json!({"frames": []}),
        &current_segment,
        None,
        &available_assets,
        "风格模板：京阿尼动画风格",
        PromptOutputLanguage::ZhCn,
        10,
        "16:9",
        &reference_ids,
    )
    .render(FinalPromptMode::Boundary)
    .expect("boundary prompt builder should render");

    let first_frame_prompt = final_video_context!(
        &engine,
        &segment_plan,
        &json!({"frames": []}),
        &current_segment,
        None,
        &available_assets,
        "风格模板：京阿尼动画风格",
        PromptOutputLanguage::ZhCn,
        10,
        "16:9",
        &reference_ids,
    )
    .render(FinalPromptMode::FirstFrame)
    .expect("first-frame prompt builder should render");

    let chat_prompt = final_video_context!(
        &engine,
        &segment_plan,
        &json!({"frames": []}),
        &current_segment,
        None,
        &available_assets,
        "风格模板：京阿尼动画风格",
        PromptOutputLanguage::ZhCn,
        10,
        "16:9",
        &reference_ids,
    )
    .render(FinalPromptMode::Chat)
    .expect("chat prompt builder should render");
    let payload: Value =
        serde_json::from_str(a4n_prompt::request::json_user_message_payload(&chat_prompt).unwrap())
            .unwrap();
    assert!(
        payload["constraints"]
            .get("motion_prompt_required_sections")
            .is_none()
    );
    assert!(payload["constraints"].get("required_sections").is_none());
    assert!(
        payload["output_contract"]
            .get("chat_prompt_required_sections")
            .is_none()
    );

    for prompt in [&boundary_prompt, &first_frame_prompt, &chat_prompt] {
        assert!(prompt.contains("\"prompt_text_section_rule\""));
        assert!(prompt.contains("\"prompt_density_rule\""));
        assert!(prompt.contains("\"safe_visual_rewrite_rule\""));
        assert!(prompt.contains("\"reference_display_label_rule\""));
        assert!(prompt.contains("\"natural_language_no_internal_fields_rule\""));
        let payload: Value =
            serde_json::from_str(a4n_prompt::request::json_user_message_payload(prompt).unwrap())
                .unwrap();
        assert_eq!(payload["constraints"]["selected_duration_secs"], 10);
        for key in [
            "prompt_text_section_rule",
            "prompt_density_rule",
            "safe_visual_rewrite_rule",
            "reference_display_label_rule",
            "natural_language_no_internal_fields_rule",
        ] {
            assert!(
                payload["constraints"][key]
                    .as_str()
                    .is_some_and(|rule| !rule.is_empty()),
                "{key}"
            );
        }
        assert!(prompt.contains("不要配背景音乐"));
    }
}
