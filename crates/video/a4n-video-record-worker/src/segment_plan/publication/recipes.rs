use std::collections::{HashMap, HashSet};

use a4n_error::AppError;
use a4n_video_contract::{
    VideoSegmentExecutionRecipeV1, VideoSegmentPlanV2, carry_forward_video_segment_recipes,
    validate_video_segment_recipes_for_plan, video_segments_share_recipe_anchor,
};

pub(super) fn segment_plan_covers_required_shots(
    segments: &[VideoSegmentPlanV2],
    required_source_shot_ids: &[String],
) -> bool {
    let planned_shot_ids = segments
        .iter()
        .map(|segment| segment.source_shot_id.as_str())
        .collect::<HashSet<_>>();
    !required_source_shot_ids.is_empty()
        && required_source_shot_ids
            .iter()
            .all(|shot_id| planned_shot_ids.contains(shot_id.as_str()))
}

pub(super) fn merge_incremental_segment_plan(
    previous: Option<(&[VideoSegmentPlanV2], &[VideoSegmentExecutionRecipeV1])>,
    new_segments: Vec<VideoSegmentPlanV2>,
    new_recipes: Vec<VideoSegmentExecutionRecipeV1>,
    style: &str,
    source_shot_order: &[String],
) -> Result<(Vec<VideoSegmentPlanV2>, Vec<VideoSegmentExecutionRecipeV1>), AppError> {
    let replaced_shots = new_segments
        .iter()
        .map(|segment| segment.source_shot_id.clone())
        .collect::<HashSet<_>>();
    let new_recipes_by_number = new_recipes.iter().fold(
        HashMap::with_capacity(new_recipes.len()),
        |mut by_number, recipe| {
            by_number.entry(recipe.segment_number).or_insert(recipe);
            by_number
        },
    );
    let previous_recipes_by_number = previous.map(|(_, recipes)| {
        recipes.iter().fold(
            HashMap::with_capacity(recipes.len()),
            |mut by_number, recipe| {
                by_number.entry(recipe.segment_number).or_insert(recipe);
                by_number
            },
        )
    });
    let new_pairs = new_segments
        .into_iter()
        .map(|segment| {
            let recipe = new_recipes_by_number
                .get(&segment.segment_number)
                .copied()
                .cloned()
                .ok_or_else(|| {
                    AppError::InvalidArgument(format!(
                        "新片段 {} 缺少执行方案",
                        segment.segment_number
                    ))
                })?;
            Ok((segment, recipe))
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    let mut pairs = Vec::new();
    let mut inserted_new = false;
    if let Some((previous_segments, _)) = previous {
        for segment in previous_segments {
            if !source_shot_order.contains(&segment.source_shot_id) {
                continue;
            }
            if replaced_shots.contains(segment.source_shot_id.as_str()) {
                if !inserted_new {
                    pairs.extend(new_pairs.iter().cloned());
                    inserted_new = true;
                }
                continue;
            }
            let recipe = previous_recipes_by_number
                .as_ref()
                .and_then(|by_number| by_number.get(&segment.segment_number).copied())
                .cloned()
                .ok_or_else(|| {
                    AppError::InvalidArgument(format!(
                        "已有片段 {} 缺少执行方案",
                        segment.segment_number
                    ))
                })?;
            pairs.push((segment.clone(), recipe));
        }
    }
    if !inserted_new {
        pairs.extend(new_pairs);
    }
    let source_order = source_shot_order
        .iter()
        .enumerate()
        .map(|(index, shot_id)| (shot_id.as_str(), index))
        .collect::<HashMap<_, _>>();
    for (segment, _) in &pairs {
        if !source_order.contains_key(segment.source_shot_id.as_str()) {
            return Err(AppError::InvalidArgument(format!(
                "已有片段引用了当前拍摄剧本不存在的镜头 {}",
                segment.source_shot_id
            )));
        }
    }
    pairs.sort_by_key(|(segment, _)| {
        (
            source_order[segment.source_shot_id.as_str()],
            segment.segment_index_in_shot,
        )
    });
    for (offset, (segment, recipe)) in pairs.iter_mut().enumerate() {
        let segment_number = i32::try_from(offset + 1)
            .map_err(|_| AppError::InvalidArgument("片段数量超出 i32 范围".to_string()))?;
        segment.segment_number = segment_number;
        recipe.segment_number = segment_number;
    }
    let (segments, recipes): (Vec<_>, Vec<_>) = pairs.into_iter().unzip();
    validate_video_segment_recipes_for_plan(&recipes, &segments, style)
        .map_err(AppError::InvalidArgument)?;
    Ok((segments, recipes))
}

pub(super) fn video_segment_recipes_from_draft_for_final_plan(
    draft_segments: &[VideoSegmentPlanV2],
    draft_recipes: &[VideoSegmentExecutionRecipeV1],
    final_segments: &[VideoSegmentPlanV2],
    style: &str,
    prompt_output_language: &str,
) -> Result<Vec<VideoSegmentExecutionRecipeV1>, AppError> {
    if draft_segments.len() != final_segments.len()
        || draft_segments
            .iter()
            .zip(final_segments)
            .any(|(draft, final_segment)| !video_segments_share_recipe_anchor(draft, final_segment))
    {
        return Err(AppError::InvalidState {
            current: "segment_plan_draft_anchor_mismatch".to_string(),
            operation: "将草稿执行方案提交到正式片段规划".to_string(),
        });
    }
    carry_forward_video_segment_recipes(
        draft_segments,
        draft_recipes,
        final_segments,
        style,
        prompt_output_language,
    )
    .map_err(AppError::InvalidArgument)
}

pub(super) fn select_video_segment_recipe_state_by_shots(
    segments: Vec<VideoSegmentPlanV2>,
    recipes: Vec<VideoSegmentExecutionRecipeV1>,
    included_source_shot_ids: &HashSet<String>,
    style: &str,
) -> Result<(Vec<VideoSegmentPlanV2>, Vec<VideoSegmentExecutionRecipeV1>), AppError> {
    let recipes_by_number = recipes.iter().fold(
        HashMap::with_capacity(recipes.len()),
        |mut by_number, recipe| {
            by_number.entry(recipe.segment_number).or_insert(recipe);
            by_number
        },
    );
    let mut selected = segments
        .into_iter()
        .filter(|segment| included_source_shot_ids.contains(&segment.source_shot_id))
        .map(|segment| {
            let recipe = recipes_by_number
                .get(&segment.segment_number)
                .copied()
                .cloned()
                .ok_or_else(|| AppError::InvalidState {
                    current: format!("missing_recipe_for_segment:{}", segment.segment_number),
                    operation: "筛选片段规划草稿执行方案".to_string(),
                })?;
            Ok((segment, recipe))
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    for (index, (segment, recipe)) in selected.iter_mut().enumerate() {
        let segment_number = i32::try_from(index + 1)
            .map_err(|_| AppError::InvalidArgument("片段数量超出 i32 范围".to_string()))?;
        segment.segment_number = segment_number;
        recipe.segment_number = segment_number;
    }
    let (segments, recipes): (Vec<_>, Vec<_>) = selected.into_iter().unzip();
    validate_video_segment_recipes_for_plan(&recipes, &segments, style)
        .map_err(AppError::InvalidArgument)?;
    Ok((segments, recipes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use a4n_video_contract::{
        VIDEO_SEGMENT_RECIPES_METADATA_KEY, VideoSegmentGuidanceModeV1,
        VideoSegmentPlanDraftCheckpoint, VideoSegmentWorkflowModeV1, VideoShootingScriptIdentityV1,
        default_video_segment_recipes, load_video_segment_plan_draft_recipe_state,
        video_segment_execution_identity,
    };
    use a4n_video_host_contract::segment_plan::video_segment_plan_execution_identity;
    use serde_json::json;

    fn segment(source_shot_id: &str, segment_number: i32) -> VideoSegmentPlanV2 {
        serde_json::from_value(json!({
            "schema_version": "video_segment_plan_v2",
            "segment_number": segment_number,
            "source_shot_id": source_shot_id,
            "segment_index_in_shot": segment_number,
            "shot_segment_count": 1,
            "covered_beat_ids": [format!("{source_shot_id}-beat")],
            "title": "片段",
            "scene_summary": "场景",
            "blocking_summary": "调度",
            "spatial_anchors": [],
            "emotion_action_goals": [],
            "video_intent": {
                "hook": "钩子",
                "audience_effect": "效果",
                "rhythm": "节奏",
                "visual_priority": "视觉重点"
            },
            "emotional_arc": {
                "start": "开始",
                "turn": "转折",
                "end": "结束",
                "function": "功能"
            },
            "performance_plan": {
                "movement_path": "移动路径",
                "body_performance": "身体表演",
                "gaze_and_hands": "视线和手部",
                "pause_or_reaction": "停顿",
                "camera_relationship": "摄影机关系",
                "time_blocks": [],
                "action_script": []
            },
            "material_coverage": {
                "required_entities": [],
                "missing_or_weak_references": [],
                "risk_note": "无"
            },
            "transition_to_next": null,
            "source_span_ids": [format!("{source_shot_id}-span")],
            "duration_secs": 6,
            "aspect_ratio": "16:9",
            "reference_image_ids": []
        }))
        .unwrap()
    }

    fn draft_checkpoint(
        shot_index: usize,
        total_shots: usize,
        segments: Vec<VideoSegmentPlanV2>,
    ) -> VideoSegmentPlanDraftCheckpoint {
        let recipes = default_video_segment_recipes(&segments, "电影感", "zh_cn").unwrap();
        VideoSegmentPlanDraftCheckpoint {
            step_key: format!("video_segment_plan.shot.shot-{shot_index}"),
            extra_json: Some(json!({
                "shot_index": shot_index,
                "total_shots": total_shots,
            })),
            parsed_output_json: Some(serde_json::to_value(segments).unwrap()),
            artifacts_json: Some(json!({
                VIDEO_SEGMENT_RECIPES_METADATA_KEY: recipes,
            })),
        }
    }

    #[test]
    fn draft_state_is_ordered_once_on_the_backend() {
        let mut first = vec![segment("shot-1", 1), segment("shot-1", 2)];
        first[0].segment_index_in_shot = 1;
        first[0].shot_segment_count = 2;
        first[1].segment_index_in_shot = 2;
        first[1].shot_segment_count = 2;
        let checkpoints = vec![
            draft_checkpoint(2, 3, vec![segment("shot-2", 1)]),
            draft_checkpoint(1, 3, first),
        ];

        let (segments, recipes, completed_shot_count, total_shot_count) =
            load_video_segment_plan_draft_recipe_state(&checkpoints, "电影感").unwrap();

        assert_eq!(
            segments
                .iter()
                .map(|segment| segment.source_shot_id.as_str())
                .collect::<Vec<_>>(),
            ["shot-1", "shot-1", "shot-2"]
        );
        assert_eq!(
            recipes
                .iter()
                .map(|recipe| recipe.segment_number)
                .collect::<Vec<_>>(),
            [1, 2, 3]
        );
        assert_eq!(completed_shot_count, 2);
        assert_eq!(total_shot_count, 3);
    }

    #[test]
    fn final_plan_keeps_draft_recipe_by_stable_segment_anchor() {
        let draft_segment = segment("shot-2", 1);
        let mut draft_recipe =
            default_video_segment_recipes(std::slice::from_ref(&draft_segment), "电影感", "zh_cn")
                .unwrap()
                .remove(0);
        draft_recipe.workflow_mode = VideoSegmentWorkflowModeV1::Storyboard;
        draft_recipe.guidance_mode = VideoSegmentGuidanceModeV1::SystemFrames;
        let mut final_segment = draft_segment.clone();
        final_segment.segment_number = 3;

        let recipes = video_segment_recipes_from_draft_for_final_plan(
            &[draft_segment],
            &[draft_recipe],
            &[final_segment],
            "电影感",
            "zh_cn",
        )
        .unwrap();

        assert_eq!(recipes[0].segment_number, 3);
        assert_eq!(
            recipes[0].workflow_mode,
            VideoSegmentWorkflowModeV1::Storyboard
        );
    }

    #[test]
    fn selecting_draft_shots_drops_stale_checkpoints_and_renumbers_recipes() {
        let first = segment("shot-1", 1);
        let mut second = segment("shot-2", 2);
        second.segment_index_in_shot = 1;
        let segments = vec![first, second];
        let recipes = default_video_segment_recipes(&segments, "电影感", "zh_cn").unwrap();

        let (selected_segments, selected_recipes) = select_video_segment_recipe_state_by_shots(
            segments,
            recipes,
            &HashSet::from(["shot-2".to_string()]),
            "电影感",
        )
        .unwrap();

        assert_eq!(selected_segments.len(), 1);
        assert_eq!(selected_segments[0].source_shot_id, "shot-2");
        assert_eq!(selected_segments[0].segment_number, 1);
        assert_eq!(selected_recipes[0].segment_number, 1);
    }

    fn numbered_segment(number: i32) -> VideoSegmentPlanV2 {
        let mut value = segment(&format!("shot-{number}"), number);
        value.segment_index_in_shot = 1;
        value
    }

    #[test]
    fn incremental_plan_appends_new_shots_and_replaces_existing_shots_in_place() {
        let previous_segments = vec![numbered_segment(1), numbered_segment(2)];
        let previous_recipes =
            default_video_segment_recipes(&previous_segments, "cinematic", "zh_cn").unwrap();

        let appended_segment = numbered_segment(3);
        let appended_recipes = default_video_segment_recipes(
            std::slice::from_ref(&appended_segment),
            "cinematic",
            "zh_cn",
        )
        .unwrap();
        let (appended, appended_recipes) = merge_incremental_segment_plan(
            Some((&previous_segments, &previous_recipes)),
            vec![appended_segment],
            appended_recipes,
            "cinematic",
            &[
                "shot-1".to_string(),
                "shot-2".to_string(),
                "shot-3".to_string(),
            ],
        )
        .unwrap();
        assert_eq!(
            appended
                .iter()
                .map(|segment| segment.source_shot_id.as_str())
                .collect::<Vec<_>>(),
            vec!["shot-1", "shot-2", "shot-3"]
        );
        let source = VideoShootingScriptIdentityV1 {
            record_id: 1,
            revision: 1,
            source_revision_key: "test-revision".into(),
            source_content_sha256: "current-source".into(),
            script_sha256: "test-script".into(),
            shot_fingerprints: (1..=3)
                .map(|n| (format!("shot-{n}"), format!("shot-{n}-fingerprint")))
                .collect(),
        };
        let final_identity =
            video_segment_plan_execution_identity(&source, &appended, "cinematic", 5, "16:9")
                .unwrap();
        for (source_shot_id, segment_number) in [("shot-1", 1), ("shot-3", 3)] {
            let recipe = appended_recipes
                .iter()
                .find(|recipe| recipe.segment_number == segment_number);
            video_segment_execution_identity(
                final_identity.clone(),
                7,
                recipe.unwrap(),
                (source_shot_id, 1),
            )
            .unwrap();
        }
        let required = vec![
            "shot-1".to_string(),
            "shot-2".to_string(),
            "shot-3".to_string(),
        ];
        assert!(segment_plan_covers_required_shots(&appended, &required));
        assert!(!segment_plan_covers_required_shots(&appended, &[]));
        assert!(!segment_plan_covers_required_shots(
            &appended,
            &["shot-4".to_string()]
        ));

        let unordered_previous = vec![numbered_segment(1), numbered_segment(3)];
        let unordered_recipes =
            default_video_segment_recipes(&unordered_previous, "cinematic", "zh_cn").unwrap();
        let middle_segment = numbered_segment(2);
        let middle_recipes = default_video_segment_recipes(
            std::slice::from_ref(&middle_segment),
            "cinematic",
            "zh_cn",
        )
        .unwrap();
        let (ordered, _) = merge_incremental_segment_plan(
            Some((&unordered_previous, &unordered_recipes)),
            vec![middle_segment],
            middle_recipes,
            "cinematic",
            &required,
        )
        .unwrap();
        assert_eq!(
            ordered
                .iter()
                .map(|segment| segment.source_shot_id.as_str())
                .collect::<Vec<_>>(),
            vec!["shot-1", "shot-2", "shot-3"]
        );

        let mut replacement = numbered_segment(9);
        replacement.source_shot_id = "shot-1".to_string();
        replacement.title = "replacement".to_string();
        let replacement_recipes =
            default_video_segment_recipes(std::slice::from_ref(&replacement), "cinematic", "zh_cn")
                .unwrap();
        let (replaced, _) = merge_incremental_segment_plan(
            Some((&previous_segments, &previous_recipes)),
            vec![replacement],
            replacement_recipes,
            "cinematic",
            &["shot-1".to_string(), "shot-2".to_string()],
        )
        .unwrap();
        assert_eq!(replaced[0].source_shot_id, "shot-1");
        assert_eq!(replaced[0].title, "replacement");
        assert_eq!(replaced[1].source_shot_id, "shot-2");
        let (remaining, _) = merge_incremental_segment_plan(
            Some((&previous_segments, &previous_recipes)),
            Vec::new(),
            Vec::new(),
            "cinematic",
            &["shot-2".to_string()],
        )
        .unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].source_shot_id, "shot-2");
        assert_eq!(remaining[0].segment_number, 1);
        assert_eq!(
            a4n_video_contract::video_segment_content_fingerprint(&remaining[0]).unwrap(),
            a4n_video_contract::video_segment_content_fingerprint(&previous_segments[1]).unwrap()
        );

        let unknown = numbered_segment(3);
        let unknown_recipes =
            default_video_segment_recipes(std::slice::from_ref(&unknown), "cinematic", "zh_cn")
                .unwrap();
        assert!(
            merge_incremental_segment_plan(
                None,
                vec![unknown],
                unknown_recipes,
                "cinematic",
                &["shot-1".to_string()],
            )
            .unwrap_err()
            .to_string()
            .contains("当前拍摄剧本不存在")
        );
    }
}
