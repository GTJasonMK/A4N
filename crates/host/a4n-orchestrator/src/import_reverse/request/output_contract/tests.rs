//! 反推输出合同测试。

use super::{reverse_output_contract, reverse_output_schema};
use crate::import_reverse::ReverseEngineeringTarget;

#[test]
fn blueprint_contract_has_no_book_length_fields() {
    let contract = reverse_output_contract(ReverseEngineeringTarget::Blueprint);
    let required = contract["required_top_level_fields"]
        .as_array()
        .expect("required fields should be an array");
    let schema = reverse_output_schema(ReverseEngineeringTarget::Blueprint);
    for field in ["total_chapters", "needs_part_outlines", "chapters_per_part"] {
        assert!(!required.iter().any(|value| value == field), "{field}");
        assert!(schema["properties"].get(field).is_none(), "{field}");
    }
    assert!(contract.get("optional_top_level_fields").is_none());
}

#[test]
fn outline_word_count_target_is_optional_positive_number() {
    let contract = reverse_output_contract(ReverseEngineeringTarget::Outline);
    let item_fields = contract["item_fields"]
        .as_array()
        .expect("item fields should be an array");
    let optional = contract["optional_item_fields"]
        .as_array()
        .expect("optional item fields should be an array");

    assert!(!item_fields.iter().any(|field| field == "word_count_target"));
    assert!(optional.iter().any(|field| field == "word_count_target"));
    assert_eq!(
        contract["numeric_rules"]["word_count_target"],
        "如输出，必须为正整数"
    );
}
