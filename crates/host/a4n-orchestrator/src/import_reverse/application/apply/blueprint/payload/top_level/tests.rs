use serde_json::json;

use super::validate_reverse_blueprint_top_level_keys;
use crate::import_reverse::application::apply::blueprint::test_support::canonical_payload;

#[test]
fn rejects_unknown_fields() {
    let mut data = canonical_payload();
    data["legacy_notes"] = json!("旧字段");

    let err = validate_reverse_blueprint_top_level_keys(&data)
        .expect_err("unknown reverse blueprint fields must fail");

    assert!(err.contains("未知字段 legacy_notes"));
}

#[test]
fn rejects_retired_length_targets() {
    for field in ["total_chapters", "needs_part_outlines", "chapters_per_part"] {
        let mut data = canonical_payload();
        data[field] = json!(100);
        let error = validate_reverse_blueprint_top_level_keys(&data).unwrap_err();
        assert!(error.contains(field));
    }
}

#[test]
fn rejects_derived_fields() {
    let mut data = canonical_payload();
    data["needs_part_outlines"] = json!(false);
    data["chapters_per_part"] = json!(25);
    data["chapter_outline"] = json!([]);

    let err = validate_reverse_blueprint_top_level_keys(&data)
        .expect_err("derived reverse blueprint fields must stay system-owned");

    assert!(err.contains("未知字段"));
}
