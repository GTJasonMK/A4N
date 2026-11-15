use super::*;

#[test]
fn video_units_only_add_action_bridge_for_preserved_action() {
    let mut first = segment(1);
    first.transition_to_next = Some(a4n_video_contract::VideoSegmentTransitionV1 {
        transition_type: a4n_domain::shooting_script::ShootingTransitionTypeV1::MatchCut,
        editing_mode: a4n_domain::shooting_script::ShootingEditingModeV1::Continuity,
        preserved_action: Some("角色推门动作连续完成".to_string()),
        preserved_sound: None,
        required_cut_point: None,
    });
    let second = segment(2);

    let units = video_units_for_segment_plan(&[first, second], 5).expect("video units");

    assert_eq!(units.len(), 3);
    assert!(
        units.iter().all(|unit| unit.duration_secs == 5),
        "all generated video units must use the user-selected duration"
    );
    assert!(matches!(
        &units[1].kind,
        a4n_video_contract::VideoExecutionUnitKindV2::ActionBridge(_)
    ));
    assert_eq!(
        units[1].prompt_segment.video_intent.hook,
        "角色推门动作连续完成"
    );
    assert_ne!(
        units[1].prompt_segment.performance_plan, units[0].prompt_segment.performance_plan,
        "action bridge must not copy the previous content performance plan"
    );
}

#[test]
fn environment_action_bridge_does_not_require_fake_actor() {
    let mut first = segment(1);
    first.emotion_action_goals.clear();
    first.performance_plan.action_script.clear();
    first.transition_to_next = Some(a4n_video_contract::VideoSegmentTransitionV1 {
        transition_type: a4n_domain::shooting_script::ShootingTransitionTypeV1::MatchCut,
        editing_mode: a4n_domain::shooting_script::ShootingEditingModeV1::Continuity,
        preserved_action: Some("霓虹反光从街面滑入后巷水洼".to_string()),
        preserved_sound: None,
        required_cut_point: None,
    });

    let units = video_units_for_segment_plan(&[first, segment(2)], 5).unwrap();
    let bridge = &units[1].prompt_segment;

    assert!(bridge.emotion_action_goals.is_empty());
    assert!(bridge.performance_plan.action_script.is_empty());
}

#[test]
fn target_segment_selects_content_unit_even_when_a_bridge_precedes_it() {
    let mut first = segment(1);
    first.transition_to_next = Some(a4n_video_contract::VideoSegmentTransitionV1 {
        transition_type: a4n_domain::shooting_script::ShootingTransitionTypeV1::MatchCut,
        editing_mode: a4n_domain::shooting_script::ShootingEditingModeV1::Continuity,
        preserved_action: Some("角色推门动作连续完成".to_string()),
        preserved_sound: None,
        required_cut_point: None,
    });
    let plan = vec![first, segment(2)];

    let unit = video_unit_for_target_segment(&plan, 5, 2).expect("target content unit");

    assert_eq!(unit.unit_number, 2);
    assert_eq!(unit.prompt_segment.segment_number, 2);
    assert_eq!(unit.source_segment_numbers(), [2]);
    assert!(matches!(
        &unit.kind,
        a4n_video_contract::VideoExecutionUnitKindV2::Content(_)
    ));
    assert_eq!(unit.storyboard_number, Some(2));
}

#[test]
fn target_duration_retimes_execution_without_changing_the_shared_plan() {
    use a4n_domain::chapter_visual_plan::{ChapterVisualPlanV3, SceneBindingV3, VisualPointV3};
    let mut director_plan = ChapterVisualPlanV3::starter();
    director_plan.segments[0].prompt = "角色推门后停住".into();
    director_plan.segments[0].scene_binding = Some(SceneBindingV3::Scene {
        scene_profile_id: 1,
    });
    director_plan.segments[0].use_end_point_image = true;
    director_plan.points.last_mut().unwrap().image_id = Some(9);
    director_plan.points.insert(
        1,
        VisualPointV3 {
            id: "middle".into(),
            at_ms: 4_000,
            label: "中间点".into(),
            image_id: Some(8),
            description: "推门".into(),
            reference_image_ids: vec![],
        },
    );
    let mut source = segment(1);
    source.director_constraints = Some(director_plan.project().unwrap().remove(0));
    source.duration_secs = 10;
    source.performance_plan.time_blocks[0].end_sec = 10.0;
    let original = source.clone();
    let unit = video_unit_for_target_segment(std::slice::from_ref(&source), 15, 1).unwrap();
    assert_eq!(source, original);
    assert_eq!(unit.duration_secs, 15);
    assert_eq!(unit.prompt_segment.duration_secs, 15);
    assert_eq!(
        unit.prompt_segment
            .performance_plan
            .time_blocks
            .last()
            .unwrap()
            .end_sec,
        15.0
    );
    let director = unit.prompt_segment.director_constraints.as_ref().unwrap();
    assert_eq!(director.video_duration_secs(), Ok(15));
    assert_eq!(director.keyframes[1].at_ms, 6_000);
    assert_eq!(director.keyframes[1].image_id, Some(8));
    assert_eq!(director.end_frame.as_ref().unwrap().at_ms, 15_000);
    for invalid in [0, -1, 61] {
        assert!(video_unit_for_target_segment(std::slice::from_ref(&source), invalid, 1).is_err());
    }
}

#[test]
fn sound_only_or_cut_metadata_does_not_create_action_bridge() {
    let mut first = segment(1);
    first.transition_to_next = Some(a4n_video_contract::VideoSegmentTransitionV1 {
        transition_type: a4n_domain::shooting_script::ShootingTransitionTypeV1::HardCut,
        editing_mode: a4n_domain::shooting_script::ShootingEditingModeV1::Continuity,
        preserved_action: None,
        preserved_sound: Some("门铃声延续".to_string()),
        required_cut_point: Some("铃声响起时切换".to_string()),
    });
    let units = video_units_for_segment_plan(&[first, segment(2)], 5).expect("video units");
    assert_eq!(units.len(), 2);
    assert!(units.iter().all(|unit| matches!(
        &unit.kind,
        a4n_video_contract::VideoExecutionUnitKindV2::Content(_)
    )));
    assert_eq!(expected_boundary_frame_count(&[segment(1), segment(2)]), 3);
}

#[test]
fn rejects_frame_prompt_inputs_with_mismatched_non_duration_fields() {
    let mut old_prompt = boundary_frame(1, vec![59, 77], vec![1]);
    old_prompt.duration_secs = 15;
    old_prompt.aspect_ratio = "9:16".to_string();
    let mut current_segment = segment(1);
    current_segment.duration_secs = 5;
    current_segment.aspect_ratio = "16:9".to_string();

    let err = validate_frame_prompts_for_video_prompt_inputs(
        vec![old_prompt],
        &[current_segment],
        &HashSet::from([59]),
        "首帧提示词",
    )
    .expect_err("frame prompt input with mismatched saved fields must fail");

    assert!(
        err.to_string()
            .contains("aspect_ratio 必须等于片段 1 的画幅 16:9")
    );
}

#[test]
fn allows_frame_prompt_input_duration_to_differ_from_segment_plan() {
    let mut old_prompt = boundary_frame(1, vec![59], vec![1]);
    old_prompt.duration_secs = 15;
    old_prompt.aspect_ratio = "16:9".to_string();
    let mut current_segment = segment(1);
    current_segment.duration_secs = 5;
    current_segment.aspect_ratio = "16:9".to_string();

    validate_frame_prompts_for_video_prompt_inputs(
        vec![old_prompt],
        &[current_segment],
        &HashSet::from([59]),
        "首帧提示词",
    )
    .expect("frame prompt duration is planning context and should not block reuse");
}

#[test]
fn generated_boundary_frame_prefix_stops_before_mismatched_contract_fields() {
    let segment_plan = vec![segment(1), segment(2)];
    let rows = vec![
        row_for_boundary_frame(169, boundary_frame(1, vec![59], vec![1])),
        row_for_boundary_frame(178, boundary_frame(2, vec![88, 80], vec![2])),
    ];
    let image_id_by_frame = HashMap::from([(1, 88), (2, 93)]);
    let allowed = HashSet::from([59, 80, 88, 93]);

    let prefix =
        boundary_frame_prompt_rows_prefix(rows, &segment_plan, &allowed, &image_id_by_frame)
            .expect("reusable prefix validation should stop before invalid saved contract fields");

    assert_eq!(prefix.iter().map(|row| row.id).collect::<Vec<_>>(), [169]);
}
