mod changes;
mod contracts;
mod json_patch;
mod sources;

pub use changes::{validate_evidence_ids, world_setting_document};
pub use contracts::{
    CHAPTER_FACT_FEEDBACK_STEP, CHAPTER_FACT_INDEX_STEP, DEFAULT_FEEDBACK_INTERVAL_CHAPTERS,
    FACT_APPLY_STEP, FACT_FEEDBACK_SCHEMA_VERSION, FactAssertion, FactChangeOperation,
    FactConsolidationOutput, FactMaterialChange, FactMaterialKind, FactSourceRevision, WorldFact,
    WorldFactField,
};
pub use json_patch::apply_fact_json_change;
pub use sources::pending_fact_sources;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn revision_fenced_partial_changes_preserve_unrelated_rules() {
        assert_eq!(
            world_setting_document(Some(&json!("记忆之城"))),
            json!({"premise":"记忆之城"})
        );
        assert_eq!(world_setting_document(None), json!({}));
        let mut world = json!({"core_rules": ["原规则"], "factions": ["旧城议会"]});
        let mut change = FactMaterialChange {
            material_kind: FactMaterialKind::WorldSetting,
            target_id: Some(1),
            path: "/core_rules/-".into(),
            operation: FactChangeOperation::Add,
            before: Value::Null,
            after: json!("施法损失记忆"),
            reason: "第六章明示".into(),
            source_span_ids: vec!["ch6:s1:f1".into()],
        };
        change.validate().unwrap();
        assert!(apply_fact_json_change(&mut world, &change).unwrap());
        assert_eq!(world["factions"], json!(["旧城议会"]));
        change.path = "/core_rules/0".into();
        change.operation = FactChangeOperation::Replace;
        assert!(apply_fact_json_change(&mut world, &change).is_err());
        change.before = json!("原规则");
        assert!(apply_fact_json_change(&mut world, &change).unwrap());
        change.before = change.after.clone();
        assert!(!apply_fact_json_change(&mut world, &change).unwrap());
        change.path = "/total_chapters".into();
        assert!(change.validate().is_err());
    }

    #[test]
    fn absent_root_material_can_be_added_once_without_overwriting_existing_fields() {
        for kind in [
            FactMaterialKind::CharacterVoice,
            FactMaterialKind::CharacterArcProgress,
        ] {
            let mut change = FactMaterialChange {
                material_kind: kind,
                target_id: Some(1),
                path: String::new(),
                operation: FactChangeOperation::Add,
                before: Value::Null,
                after: json!({"stage":"开始反思"}),
                reason: "本章明确行为".into(),
                source_span_ids: vec!["ch1:s1:f1".into()],
            };
            let mut document = Value::Null;
            assert!(apply_fact_json_change(&mut document, &change).unwrap());
            assert_eq!(document, change.after);
            assert!(apply_fact_json_change(&mut document, &change).is_err());
            assert_eq!(document, change.after);
            document = Value::Null;
            change.before = json!({"stage":"旧状态"});
            assert!(apply_fact_json_change(&mut document, &change).is_err());
            assert!(document.is_null());
            change.before = Value::Null;
            change.operation = FactChangeOperation::Replace;
            assert!(apply_fact_json_change(&mut document, &change).unwrap());
            change.operation = FactChangeOperation::Add;
            change.path = "/existing".into();
            document = json!({"existing":null});
            assert!(apply_fact_json_change(&mut document, &change).is_err());
            assert_eq!(document, json!({"existing":null}));
        }
    }

    #[test]
    fn coverage_counts_changed_chapters_instead_of_analysis_attempts() {
        let source = FactSourceRevision {
            chapter_id: 7,
            chapter_number: 4,
            content_revision: "body-a".into(),
            analysis_hash: "facts-a".into(),
        };
        assert!(
            pending_fact_sources(std::slice::from_ref(&source), std::slice::from_ref(&source))
                .is_empty()
        );
        let mut edited = source.clone();
        edited.analysis_hash = "facts-b".into();
        assert_eq!(pending_fact_sources(&[edited], &[source]).len(), 1);
    }

    #[test]
    fn character_feedback_requires_a_target_before_saving_model_output() {
        for kind in [
            FactMaterialKind::CharacterVoice,
            FactMaterialKind::CharacterArcProgress,
        ] {
            let mut change = FactMaterialChange {
                material_kind: kind,
                target_id: None,
                path: String::new(),
                operation: FactChangeOperation::Replace,
                before: Value::Null,
                after: json!({"stage":"开始反思"}),
                reason: "本章明确行为".into(),
                source_span_ids: vec!["ch1:s1:f1".into()],
            };
            assert!(change.validate().unwrap_err().contains("target_id"));
            change.target_id = Some(7);
            change.validate().unwrap();
            change.material_kind = FactMaterialKind::BlueprintSynopsis;
            change.target_id = None;
            change.validate().unwrap();
        }
    }

    #[test]
    fn character_feedback_rejects_non_object_values_before_persistence() {
        for kind in [
            FactMaterialKind::CharacterVoice,
            FactMaterialKind::CharacterArcProgress,
        ] {
            let mut change = FactMaterialChange {
                material_kind: kind,
                target_id: Some(1),
                path: String::new(),
                operation: FactChangeOperation::Replace,
                before: Value::Null,
                after: json!({"stage":"开始反思"}),
                reason: "本章明确行为".into(),
                source_span_ids: vec!["ch5:s1:f1".into()],
            };
            change.validate().unwrap();
            change.after = Value::Null;
            change.validate().unwrap();
            for invalid in [
                json!("开始反思"),
                json!(["开始反思"]),
                json!(1),
                json!(true),
            ] {
                change.after = invalid;
                assert!(change.validate().is_err(), "{kind:?}: {}", change.after);
            }
        }
    }

    #[test]
    fn world_feedback_requires_matching_field_assertion_and_source() {
        let mut fact = WorldFact {
            field: WorldFactField::KeyLocations,
            subject: "旧码头".into(),
            statement: "旧码头已经封闭".into(),
            assertion: FactAssertion::Observed,
            source_span_ids: vec!["ch3:s1:f1".into()],
            evidence: vec![],
        };
        let mut change = FactMaterialChange {
            material_kind: FactMaterialKind::WorldSetting,
            target_id: None,
            path: "/key_locations/-".into(),
            operation: FactChangeOperation::Add,
            before: Value::Null,
            after: json!("旧码头已封闭"),
            reason: "本章明确事实".into(),
            source_span_ids: vec!["ch3:s1:f1".into()],
        };
        change
            .validate_with_world_facts(std::slice::from_ref(&fact))
            .unwrap();
        assert!(change.validate_with_world_facts(&[]).is_err());
        for assertion in [
            FactAssertion::Reported,
            FactAssertion::Hypothetical,
            FactAssertion::Inferred,
            FactAssertion::Recollection,
        ] {
            fact.assertion = assertion;
            assert!(
                change
                    .validate_with_world_facts(std::slice::from_ref(&fact))
                    .is_err()
            );
        }
        fact.assertion = FactAssertion::Observed;
        fact.field = WorldFactField::CoreRules;
        assert!(
            change
                .validate_with_world_facts(std::slice::from_ref(&fact))
                .is_err()
        );
        fact.field = WorldFactField::KeyLocations;
        change.source_span_ids.push("ch3:s2:f1".into());
        assert!(
            change
                .validate_with_world_facts(std::slice::from_ref(&fact))
                .is_err()
        );
        change.source_span_ids.pop();
        change.path = "/history_timeline/-".into();
        fact.field = WorldFactField::HistoryTimeline;
        fact.assertion = FactAssertion::Recollection;
        change.validate_with_world_facts(&[fact]).unwrap();
    }
}
