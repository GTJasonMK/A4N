#[test]
fn parses_canonical_blueprint_response() {
    let parsed = parse_blueprint_json(&valid_blueprint()).expect("valid blueprint without a book length");

    assert_eq!(parsed.title, "星潮档案");
    assert_eq!(parsed.characters.len(), 3);
    assert_eq!(parsed.relationships[0].relationship_type, "rival");
}

#[test]
fn rejects_markdown_wrapped_json() {
    let raw = format!("```json\n{}\n```", valid_blueprint());

    assert!(parse_blueprint_json(&raw).is_err());
}

#[test]
fn rejects_retired_book_length_fields() {
    for field in ["total_chapters", "needs_part_outlines", "chapters_per_part"] {
        let mut raw: serde_json::Value = serde_json::from_str(&valid_blueprint()).unwrap();
        raw[field] = json!(100);
        let error = parse_blueprint_json(&raw.to_string()).expect_err("retired field");
        assert!(error.to_string().contains(field));
    }
}

#[test]
fn rejects_old_character_alias_fields() {
    let raw = valid_blueprint().replace(
        "\"background\":\"灾变幸存档案员\"",
        "\"identity\":\"灾变幸存档案员\"",
    );

    assert!(parse_blueprint_json(&raw).is_err());
}
