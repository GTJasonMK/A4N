use a4n_domain::shooting_script::{
    ChapterShootingScriptSchemaVersion, ChapterShootingScriptV2, ShootingBlockingV1,
    ShootingCameraAngleV1, ShootingCameraHeightV1, ShootingCameraMovementV1,
    ShootingContinuityIntentV1, ShootingCoverageV1, ShootingDirectingStatementV1,
    ShootingEditingModeV1, ShootingPerformanceBeatV2, ShootingSceneV2, ShootingShotSizeV1,
    ShootingShotV2, ShootingSoundDesignV1, ShootingSpatialContinuityV1, ShootingViewpointModeV1,
    ShootingViewpointV1, ShootingVisualPlanSourceV1,
};
use a4n_video_host_contract::segment_plan::video_projection_from_shooting_script;

pub(in crate::video) fn test_chapter_shooting_script(
    source_span_id: &str,
) -> ChapterShootingScriptV2 {
    let beat = |beat_index: u32, beat_id: &str, visible_action: &str| ShootingPerformanceBeatV2 {
        beat_index,
        beat_id: beat_id.to_string(),
        source_span_ids: vec![source_span_id.to_string()],
        user_addition_ids: Vec::new(),
        actor: Some("小宦官".to_string()),
        objective: "确认殿内异常".to_string(),
        obstacle: "昏暗环境遮蔽视线".to_string(),
        visible_action: visible_action.to_string(),
        reaction: None,
        expression: Some("紧张".to_string()),
        gaze: Some("看向右后方暗廊".to_string()),
        pose_or_movement: Some("放慢脚步并收紧肩膀".to_string()),
        dialogue_intent: None,
        audience_question: "暗处是否有人".to_string(),
        answer_or_delay: "暂不揭示".to_string(),
        knowledge_delta: vec!["殿内存在异常".to_string()],
        relationship_delta: None,
        spatial_change: Some("从殿门外进入殿内".to_string()),
        entry_state: "谨慎".to_string(),
        exit_state: "紧张".to_string(),
        required: true,
    };
    let shot = |shot_index: u32,
                shot_id: &str,
                title: &str,
                purpose: &str,
                first_beat: ShootingPerformanceBeatV2,
                second_beat: ShootingPerformanceBeatV2| {
        ShootingShotV2 {
            shot_index,
            shot_id: shot_id.to_string(),
            title: title.to_string(),
            source_span_ids: vec![source_span_id.to_string()],
            visual_shot_id: None,
            planned_start_ms: None,
            planned_end_ms: None,
            user_addition_ids: Vec::new(),
            visual_constraints: None,
            coverage: ShootingCoverageV1::MustShow,
            narrative_purpose: purpose.to_string(),
            subject: "小宦官".to_string(),
            shot_size: ShootingShotSizeV1::Medium,
            camera_angle: ShootingCameraAngleV1::EyeLevel,
            camera_height: ShootingCameraHeightV1::Eye,
            lens_intent: "保持空间关系清晰".to_string(),
            camera_movement: ShootingCameraMovementV1::PushIn,
            composition: "小宦官位于画面中央偏左，暗廊保持在右后方".to_string(),
            spatial_anchors: vec!["殿门".to_string(), "暗廊入口".to_string()],
            blocking: ShootingBlockingV1 {
                start: "殿门外".to_string(),
                movement: "进入殿内并回望".to_string(),
                end: "暗廊入口前".to_string(),
            },
            performance_beats: vec![first_beat, second_beat],
            dialogue_cues: Vec::new(),
            sound: ShootingSoundDesignV1 {
                dialogue: Vec::new(),
                environment: vec!["空旷殿内回声".to_string()],
                effects: vec!["推门声".to_string()],
                music: Vec::new(),
                silence: vec!["回望前短暂停顿".to_string()],
            },
            camera_start_state: "平视中景".to_string(),
            camera_end_state: "平视中景保持空间连续".to_string(),
            start_state: "小宦官在殿门外保持谨慎".to_string(),
            end_state: "小宦官在暗廊入口前压住恐惧".to_string(),
            transition_in: "从殿门外动作开始".to_string(),
            transition_out: "停在暗廊入口前保留悬念".to_string(),
            continuity_requirements: vec!["暗廊始终位于画面右后方".to_string()],
        }
    };

    ChapterShootingScriptV2 {
        schema_version: ChapterShootingScriptSchemaVersion::V2,
        visual_plan_source: None,
        user_additions: Vec::new(),
        directing_statement: Some(ShootingDirectingStatementV1 {
            central_dramatic_question: "小宦官能否确认暗处异常".to_string(),
            protagonist_throughline: "进入殿内并克制恐惧".to_string(),
            audience_experience: "逐步感到悬疑和压迫".to_string(),
            viewpoint_strategy: "限制在小宦官的感知范围".to_string(),
            visual_strategy: "保持殿门与暗廊的稳定空间关系".to_string(),
            spatial_strategy: "人物从左前方向右后方暗廊移动".to_string(),
            sound_strategy: "用推门声和停顿制造紧张".to_string(),
            rhythm_strategy: "缓慢进入，停顿，回望".to_string(),
        }),
        scenes: vec![ShootingSceneV2 {
            scene_index: 1,
            scene_identity: "palace_hall".to_string(),
            sequence_index: 1,
            narrative_unit_index: 1,
            timeline_position: 1,
            intercut_group_id: None,
            editing_mode: ShootingEditingModeV1::Continuity,
            transition_contracts: Vec::new(),
            title: "夜入宫殿".to_string(),
            slugline: "内景 宫殿 夜".to_string(),
            location: Some("宫殿".to_string()),
            time_of_day: Some("夜".to_string()),
            participants: vec!["小宦官".to_string()],
            focal_character: Some("小宦官".to_string()),
            source_span_ids: vec![source_span_id.to_string()],
            visual_narrative_unit_id: None,
            user_addition_ids: Vec::new(),
            dramatic_question: "暗处是否存在威胁".to_string(),
            scene_objective: "确认殿内状况".to_string(),
            scene_obstacle: "昏暗与未知威胁".to_string(),
            relationship_before: "小宦官独自行动".to_string(),
            relationship_after: "小宦官意识到自己可能被观察".to_string(),
            audience_knowledge_before: vec!["殿内昏暗".to_string()],
            audience_knowledge_after: vec!["暗廊可能存在异常".to_string()],
            withheld_information: vec!["暗处人物身份".to_string()],
            viewpoint: ShootingViewpointV1 {
                mode: ShootingViewpointModeV1::LimitedThirdPerson,
                anchor_character: Some("小宦官".to_string()),
                information_strategy: "只展示小宦官可感知的信息".to_string(),
            },
            spatial_continuity: ShootingSpatialContinuityV1 {
                continuity_intent: ShootingContinuityIntentV1::Transparent,
                primary_axis: Some("殿门到暗廊入口".to_string()),
                screen_direction: Some("由左向右后方".to_string()),
                reorientation_strategy: None,
            },
            sound_strategy: "突出推门声、脚步声和停顿".to_string(),
            entry_state: "小宦官站在殿门外".to_string(),
            exit_state: "小宦官停在暗廊入口前".to_string(),
            shots: vec![
                shot(
                    1,
                    "shot-1",
                    "入殿",
                    "建立宫殿空间并让人物察觉异常",
                    beat(1, "beat-1", "小宦官推门入殿并放慢脚步"),
                    beat(2, "beat-2", "小宦官停步观察并察觉暗处异常"),
                ),
                shot(
                    2,
                    "shot-2",
                    "回望",
                    "延续紧张并保留暗廊悬念",
                    beat(1, "beat-3", "小宦官停步回头看向右后方暗廊"),
                    beat(2, "beat-4", "小宦官轻微后缩并压住恐惧"),
                ),
            ],
        }],
    }
}

pub(in crate::video) fn test_director_bound_shooting_script(
    source_span_id: &str,
    duration_secs: i32,
) -> ChapterShootingScriptV2 {
    use a4n_domain::chapter_visual_plan::{ChapterVisualPlanV3, SceneBindingV3, VisualPointV3};
    let mut script = test_chapter_shooting_script(source_span_id);
    let mut plan = ChapterVisualPlanV3::starter();
    let duration_ms = duration_secs as u64 * 1000;
    plan.points[1].at_ms = duration_ms * 2;
    plan.points.insert(
        1,
        VisualPointV3 {
            id: "middle".into(),
            at_ms: duration_ms,
            label: "切点".into(),
            image_id: None,
            description: "门口".into(),
            reference_image_ids: Vec::new(),
        },
    );
    plan.segments[0].end_point_id = "middle".into();
    plan.segments[0].prompt = "进入房间".into();
    plan.segments[0].scene_binding = Some(SceneBindingV3::Scene {
        scene_profile_id: 1,
    });
    let mut second = plan.segments[0].clone();
    second.id = "shot-2".into();
    second.start_point_id = "middle".into();
    second.end_point_id = "end".into();
    plan.segments.push(second);
    for (shot, planned) in script.scenes[0]
        .shots
        .iter_mut()
        .zip(plan.project().unwrap())
    {
        shot.bind_director_constraints(&planned).unwrap();
    }
    script.visual_plan_source = Some(ShootingVisualPlanSourceV1 {
        plan_id: 1,
        plan_version: 1,
        plan_sha256: a4n_domain::generation::canonical_json_sha256(&plan).unwrap(),
    });
    script
}

pub(in crate::video) fn test_video_execution_shot(
    duration_secs: i32,
) -> a4n_video_contract::VideoExecutionShotV3 {
    let script = test_director_bound_shooting_script("ch1:s1:f1", duration_secs);
    let mut projection = video_projection_from_shooting_script(
        &script,
        a4n_video_contract::VideoShootingScriptIdentityV1 {
            record_id: 1,
            revision: 1,
            source_revision_key: "revision-1".into(),
            source_content_sha256: "a".repeat(64),
            script_sha256: "b".repeat(64),
            shot_fingerprints: Default::default(),
        },
    )
    .expect("test director shot should project");
    projection.scenes[0].shots.remove(0)
}

fn test_segment_performance_plan(
    duration_secs: i32,
    movement_path: &str,
    visible_action: &str,
    gaze: &str,
    camera_relationship: &str,
) -> Value {
    json!({
        "movement_path": movement_path,
        "body_performance": "肩膀收紧，重心随动作缓慢移动，结束时稳定停住。",
        "gaze_and_hands": format!("视线{gaze}，双手保持与当前动作一致的可见状态。"),
        "pause_or_reaction": "动作完成后停半拍，让紧张反应和结尾状态清楚可见。",
        "camera_relationship": camera_relationship,
        "time_blocks": [{
            "start_sec": 0,
            "end_sec": duration_secs,
            "camera": camera_relationship,
            "subject_action": visible_action,
            "continuity_target": "保持人物身份、服装、空间锚点和光源方向连续。"
        }],
        "action_script": [{
            "character": "小宦官",
            "body": "肩膀收紧，重心缓慢移动后稳定停住。",
            "movement": visible_action,
            "hands": "双手保持与当前动作一致的可见状态，不凭空新增道具。",
            "gaze": gaze,
            "timing": "全段"
        }]
    })
}
