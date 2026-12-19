use super::{is_video_reference_image_candidate, resolve_video_reference_image_project_ids};
use a4n_domain::image::IMAGE_TYPE_SCENE_MATERIAL;
use a4n_domain::media::GeneratedImageRecord;
use a4n_video_host_contract::prompt_context::available_video_image_ids;
use serde_json::json;

#[test]
fn available_video_image_ids_rejects_invalid_extra_id_instead_of_filtering() {
    let assets = json!([{"image_id": 9, "role": "portrait"}]);
    let err =
        available_video_image_ids(&assets, &[4, 0]).expect_err("invalid extra id should fail");

    assert!(
        err.to_string()
            .contains("reference_image_ids[1] 必须为正整数")
    );
}

#[test]
fn available_video_image_ids_rejects_invalid_asset_entry_instead_of_filtering() {
    let assets = json!([{"image_id": 9}, {"image_id": -1}]);
    let err = available_video_image_ids(&assets, &[4])
        .expect_err("invalid available asset id should fail");

    assert!(
        err.to_string()
            .contains("available_assets[1].image_id 必须为正整数")
    );
}

#[test]
fn video_reference_candidate_keeps_original_scope_rules() {
    assert!(is_video_reference_image_candidate(
        &reference_test_image(Some(7), "scene"),
        7
    ));
    assert!(is_video_reference_image_candidate(
        &reference_test_image(None, "scene"),
        7
    ));
    let mut reusable = reference_test_image(Some(9), IMAGE_TYPE_SCENE_MATERIAL);
    reusable.metadata_json = Some(json!({"profile_kind": "scene", "profile_id": 3}));
    assert!(is_video_reference_image_candidate(&reusable, 7));
    assert!(!is_video_reference_image_candidate(
        &reference_test_image(Some(9), "scene"),
        7
    ));
}

#[test]
fn video_reference_project_scope_is_validated_and_deduplicated() {
    assert!(
        resolve_video_reference_image_project_ids(Vec::new(), &[20, 10])
            .unwrap_err()
            .contains("image_project_ids 不能为空")
    );
    assert_eq!(
        resolve_video_reference_image_project_ids(vec![20, 10, 20], &[20, 10]).unwrap(),
        vec![10, 20]
    );
    assert!(
        resolve_video_reference_image_project_ids(vec![10, 0], &[10])
            .unwrap_err()
            .contains("image_project_ids[1] 必须为正整数")
    );
    assert!(
        resolve_video_reference_image_project_ids(vec![10, 99], &[10, 20])
            .unwrap_err()
            .contains("不属于当前视频项目允许的素材项目：99")
    );
}

fn reference_test_image(chapter_id: Option<i64>, image_type: &str) -> GeneratedImageRecord {
    GeneratedImageRecord {
        id: 1,
        project_id: 1,
        image_type: image_type.to_string(),
        file_path: "images/material.png".to_string(),
        prompt: "material".to_string(),
        model: "image-model".to_string(),
        width: 512,
        height: 512,
        file_size: None,
        ai_score: None,
        is_favorite: false,
        chapter_id,
        panel_id: None,
        metadata_json: None,
        created_at: chrono::NaiveDate::from_ymd_opt(2026, 5, 3)
            .unwrap()
            .and_hms_opt(10, 0, 0)
            .unwrap(),
    }
}
