use super::*;
use a4n_domain::source_spans::SourceSpan;
use a4n_video_contract::{
    VideoExecutionProjectionV3, VideoSegmentPlanV2, VideoShootingScriptIdentityV1,
};
use a4n_video_host_contract::preparation::{
    VideoSegmentPlanShotSource, VideoSegmentPlanValidation,
};
use a4n_video_record_worker::validate_video_segment_plan;
use serde_json::json;

fn single_shot_projection(
    source_span_id: &str,
    duration_secs: i32,
    beat_count: usize,
) -> VideoExecutionProjectionV3 {
    let mut script =
        crate::video::tests::test_director_bound_shooting_script(source_span_id, duration_secs);
    script.scenes[0].shots.truncate(1);
    script.scenes[0].shots[0]
        .performance_beats
        .truncate(beat_count);
    super::super::video_projection_from_shooting_script(
        &script,
        VideoShootingScriptIdentityV1 {
            record_id: 1,
            revision: 1,
            source_revision_key: "test-revision".to_string(),
            source_content_sha256: "a".repeat(64),
            script_sha256: "b".repeat(64),
            shot_fingerprints: Default::default(),
        },
    )
    .unwrap()
}

fn repeated_segment_plan_json(
    segment_count: usize,
    duration_secs: i32,
    covered_beat_ids: &[&str],
) -> String {
    let mut response: Value = serde_json::from_str(
        &crate::video::tests::segment_plan_json_for_shot(1, Some(duration_secs)),
    )
    .unwrap();
    let mut segment = response["segments"][0].clone();
    segment["covered_beat_ids"] = json!(covered_beat_ids);
    response["segments"] = json!(vec![segment; segment_count]);
    response.to_string()
}

fn validate_raw_shot(
    raw: &str,
    source_spans: &[SourceSpan],
    projection: &VideoExecutionProjectionV3,
) -> Result<Vec<VideoSegmentPlanV2>, AppError> {
    let allowed = source_spans
        .iter()
        .map(|span| span.id.clone())
        .collect::<Vec<_>>();
    validate_video_segment_plan(VideoSegmentPlanValidation::Shot {
        shot: projection.shot("shot-1").unwrap().into(),
        source_span_ids: allowed,
        source: VideoSegmentPlanShotSource::Generated { output: raw.into() },
    })
}

#[test]
fn per_shot_validation_rejects_invalid_terminal_delimiters() {
    let source_spans = a4n_domain::source_spans::source_spans_for_content(1, 1, "章节正文");
    let projection = single_shot_projection(&source_spans[0].id, 6, 1);
    let raw = repeated_segment_plan_json(1, 6, &["beat-1"]);
    assert!(validate_raw_shot(&format!("{raw}]}}"), &source_spans, &projection,).is_err());
}

#[test]
fn director_shot_cannot_be_split_into_extra_segments() {
    let source_spans = a4n_domain::source_spans::source_spans_for_content(1, 1, "章节正文");
    let projection = single_shot_projection(&source_spans[0].id, 2, 2);
    let error = validate_raw_shot(
        &repeated_segment_plan_json(2, 2, &["beat-1", "beat-2"]),
        &source_spans,
        &projection,
    )
    .unwrap_err();

    assert!(error.to_string().contains("不能重新拆镜头"));
}

#[test]
fn per_shot_checkpoint_contains_backend_derived_card_fields() {
    let source_spans = a4n_domain::source_spans::source_spans_for_content(1, 1, "章节正文");
    let projection = single_shot_projection(&source_spans[0].id, 6, 1);
    let segments = validate_raw_shot(
        &repeated_segment_plan_json(1, 6, &["beat-1"]),
        &source_spans,
        &projection,
    )
    .unwrap();

    let checkpoint = serde_json::to_value(&segments).unwrap();
    assert_eq!(checkpoint[0]["segment_number"], 1);
    assert_eq!(checkpoint[0]["duration_secs"], 6);
    assert_eq!(checkpoint[0]["aspect_ratio"], "16:9");
}

#[test]
fn checkpoint_output_requires_current_canonical_segment_contract() {
    let source_spans = a4n_domain::source_spans::source_spans_for_content(1, 1, "章节正文");
    let projection = single_shot_projection(&source_spans[0].id, 6, 1);
    let raw = repeated_segment_plan_json(1, 6, &["beat-1"]);
    let input: Value = serde_json::from_str(&raw).unwrap();
    let parsed =
        serde_json::to_value(validate_raw_shot(&raw, &source_spans, &projection).unwrap()).unwrap();
    let error = ensure_checkpoint_parsed_output_matches(&input["segments"], &parsed, "测试镜头")
        .unwrap_err();

    assert!(
        error
            .to_string()
            .contains("checkpoint_parsed_output_mismatch")
    );
}

#[test]
fn published_shot_is_renumbered_with_the_same_canonical_output() {
    let source_spans = a4n_domain::source_spans::source_spans_for_content(1, 1, "章节正文");
    let projection = single_shot_projection(&source_spans[0].id, 6, 1);
    let generated = validate_raw_shot(
        &repeated_segment_plan_json(1, 6, &["beat-1"]),
        &source_spans,
        &projection,
    )
    .unwrap();
    let mut segments = generated.clone();
    segments[0].segment_number = 4;
    let reused = validate_video_segment_plan(VideoSegmentPlanValidation::Shot {
        shot: projection.shot("shot-1").unwrap().into(),
        source_span_ids: vec![source_spans[0].id.clone()],
        source: VideoSegmentPlanShotSource::Published { segments },
    })
    .unwrap();
    assert_eq!(reused, generated);
}

#[test]
fn incomplete_published_shot_is_rejected_instead_of_silently_skipped() {
    let source_spans = a4n_domain::source_spans::source_spans_for_content(1, 1, "章节正文");
    let projection = single_shot_projection(&source_spans[0].id, 2, 2);
    let mut segments = validate_raw_shot(
        &repeated_segment_plan_json(1, 2, &["beat-1", "beat-2"]),
        &source_spans,
        &projection,
    )
    .unwrap();
    segments[0].shot_segment_count = 2;
    let error = validate_video_segment_plan(VideoSegmentPlanValidation::Shot {
        shot: projection.shot("shot-1").unwrap().into(),
        source_span_ids: vec![source_spans[0].id.clone()],
        source: VideoSegmentPlanShotSource::Published { segments },
    })
    .unwrap_err();

    assert!(error.to_string().contains("改变了导演编排约束"), "{error}");
}

#[test]
fn per_shot_validation_rejects_unnecessary_duplicate_beat_coverage() {
    let source_spans = a4n_domain::source_spans::source_spans_for_content(1, 1, "章节正文");
    let projection = single_shot_projection(&source_spans[0].id, 2, 2);
    let raw = repeated_segment_plan_json(1, 2, &["beat-1", "beat-1", "beat-2"]);
    let error = validate_raw_shot(&raw, &source_spans, &projection).unwrap_err();
    assert!(error.to_string().contains("包含重复 beat_id"));
}

#[test]
fn director_shot_still_requires_every_required_beat() {
    let source_spans = a4n_domain::source_spans::source_spans_for_content(1, 1, "章节正文");
    let projection = single_shot_projection(&source_spans[0].id, 1, 2);
    let raw = repeated_segment_plan_json(1, 1, &["beat-1"]);
    let error = validate_raw_shot(&raw, &source_spans, &projection).unwrap_err();

    assert!(
        error
            .to_string()
            .contains("必须覆盖镜头 shot-1 的必需动作节拍 beat_id beat-2 一次")
    );
}

#[test]
fn covered_beats_preserve_script_order() {
    let source_spans = a4n_domain::source_spans::source_spans_for_content(1, 1, "章节正文");
    let projection = single_shot_projection(&source_spans[0].id, 6, 2);
    validate_raw_shot(
        &repeated_segment_plan_json(1, 6, &["beat-1", "beat-2"]),
        &source_spans,
        &projection,
    )
    .unwrap();
    let error = validate_raw_shot(
        &repeated_segment_plan_json(1, 6, &["beat-2", "beat-1"]),
        &source_spans,
        &projection,
    )
    .unwrap_err();
    assert!(error.to_string().contains("拍摄剧本节拍顺序"), "{error}");
}
