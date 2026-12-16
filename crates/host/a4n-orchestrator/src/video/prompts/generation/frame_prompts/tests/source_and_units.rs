use super::*;
use a4n_video_host_contract::execution_unit::content_video_unit;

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
    let unit = content_video_unit(&source, 15, 1).unwrap();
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
        assert!(content_video_unit(&source, invalid, 1).is_err());
    }
}
