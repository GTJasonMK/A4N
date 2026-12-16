use serde_json::json;

use super::fixtures::{test_generation_spec, test_spec_input};

const SPEC_STATUS_COMPLETED_FOR_TEST: &str = "completed";

#[test]
fn generation_spec_content_unchanged_preserves_existing_status() {
    let input = test_spec_input(json!({
        "canonical_key": "galgame:10:background:scene:100",
        "asset_kind": "background",
        "scene": {"id": 100}
    }));
    let source_version_hash = "snapshot-hash";
    let mut existing = test_generation_spec(&input, source_version_hash);
    existing.status = SPEC_STATUS_COMPLETED_FOR_TEST.to_string();

    assert!(!a4n_db::galgame::galgame_generation_spec_content_changed(
        &existing,
        &input,
        source_version_hash
    ));
    assert_eq!(existing.status, SPEC_STATUS_COMPLETED_FOR_TEST);
}

#[test]
fn generation_spec_content_change_resets_existing_spec_to_draft_path() {
    let input = test_spec_input(json!({
        "canonical_key": "galgame:10:background:scene:100",
        "asset_kind": "background",
        "scene": {"id": 100, "background_note": "雨夜月台"}
    }));
    let old_params = json!({
        "canonical_key": "galgame:10:background:scene:100",
        "asset_kind": "background",
        "scene": {"id": 100, "background_note": "晴天月台"}
    });
    let source_version_hash = "same-snapshot-hash";
    let mut existing = test_generation_spec(&input, source_version_hash);
    existing.params_json = old_params;
    existing.status = SPEC_STATUS_COMPLETED_FOR_TEST.to_string();

    assert!(a4n_db::galgame::galgame_generation_spec_content_changed(
        &existing,
        &input,
        source_version_hash,
    ));
}

#[test]
fn generation_spec_content_change_detects_legacy_canvas_context() {
    let input = test_spec_input(json!({
        "canonical_key": "galgame:10:background:scene:100",
        "asset_kind": "background",
        "scene": {"id": 100}
    }));
    let source_version_hash = "snapshot-hash";
    let mut existing = test_generation_spec(&input, source_version_hash);
    existing.canvas_text_asset_id = Some(99);

    assert!(a4n_db::galgame::galgame_generation_spec_content_changed(
        &existing,
        &input,
        source_version_hash
    ));
}
