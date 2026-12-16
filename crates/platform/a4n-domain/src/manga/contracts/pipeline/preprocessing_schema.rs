use schemars::{Schema, SchemaGenerator};
use serde_json::{Value, json};

use super::MangaPreprocessingV3;

enum Shape {
    Object(&'static [(&'static str, Shape)]),
    ClosedObject(&'static [(&'static str, Shape)]),
    Map(&'static Shape),
    Array {
        items: &'static Shape,
        min: Option<usize>,
        max: Option<usize>,
    },
    Text,
    BoundedText(usize),
    NullableText,
    Choice(&'static [&'static str]),
    Index,
    Boolean,
}

impl Shape {
    fn schema(&self) -> Value {
        match self {
            Self::Object([]) => json!({"type": "object"}),
            Self::Object(fields) | Self::ClosedObject(fields) => {
                let properties = fields
                    .iter()
                    .map(|(name, shape)| (name.to_string(), shape.schema()))
                    .collect::<serde_json::Map<_, _>>();
                let mut required = fields.iter().map(|(name, _)| name).collect::<Vec<_>>();
                if matches!(self, Self::ClosedObject(_)) {
                    required.sort_unstable();
                    json!({"type":"object","required":required,"properties":properties,"additionalProperties":false})
                } else {
                    json!({"type":"object","required":required,"properties":properties})
                }
            }
            Self::Map(items) => json!({"type":"object","additionalProperties":items.schema()}),
            Self::Array { items, min, max } => {
                let mut value = json!({"type": "array", "items": items.schema()});
                if let Some(min) = min {
                    value["minItems"] = json!(min);
                }
                if let Some(max) = max {
                    value["maxItems"] = json!(max);
                }
                value
            }
            Self::Text | Self::BoundedText(_) => {
                let mut schema = json!({"type":"string","minLength":1,"pattern":r"\S"});
                if let Self::BoundedText(max) = self {
                    schema["maxLength"] = json!(max);
                }
                schema
            }
            Self::NullableText => json!({"type":["string","null"]}),
            Self::Choice(values) => json!({"enum":values}),
            Self::Index => json!({"type":"integer","minimum":0}),
            Self::Boolean => json!({"type":"boolean"}),
        }
    }

    fn validate(&self, value: &Value, path: &str) -> Result<(), String> {
        match self {
            Self::Object(fields) | Self::ClosedObject(fields) => {
                let object = value
                    .as_object()
                    .ok_or_else(|| format!("{path} 必须是对象"))?;
                for (name, shape) in *fields {
                    let path = format!("{path}.{name}");
                    let field = object
                        .get(*name)
                        .ok_or_else(|| format!("{path} 缺少字段"))?;
                    shape.validate(field, &path)?;
                }
                if matches!(self, Self::ClosedObject(_)) && object.len() != fields.len() {
                    return Err(format!("{path} 含有未声明的字段"));
                }
            }
            Self::Map(items) => {
                let object = value
                    .as_object()
                    .ok_or_else(|| format!("{path} 必须是对象"))?;
                for (key, value) in object {
                    items.validate(value, &format!("{path}.{key}"))?;
                }
            }
            Self::Array { items, min, max } => {
                let array = value
                    .as_array()
                    .ok_or_else(|| format!("{path} 必须是数组"))?;
                if min.is_some_and(|min| array.len() < min)
                    || max.is_some_and(|max| array.len() > max)
                {
                    return Err(format!("{path} 数组长度不符合合同"));
                }
                for (index, item) in array.iter().enumerate() {
                    items.validate(item, &format!("{path}[{index}]"))?;
                }
            }
            Self::Text | Self::BoundedText(_) => {
                let text = value
                    .as_str()
                    .filter(|value| !value.trim().is_empty())
                    .ok_or_else(|| format!("{path} 必须是非空字符串"))?;
                if let Self::BoundedText(max) = self
                    && text.chars().count() > *max
                {
                    return Err(format!("{path} 超过 {max} 字符"));
                }
            }
            Self::NullableText if !(value.is_null() || value.is_string()) => {
                return Err(format!("{path} 必须是字符串或 null"));
            }
            Self::Choice(items) if value.as_str().is_none_or(|text| !items.contains(&text)) => {
                return Err(format!("{path} 的值不符合合同"));
            }
            Self::Index
                if !value
                    .as_f64()
                    .is_some_and(|number| number >= 0.0 && number.fract() == 0.0) =>
            {
                return Err(format!("{path} 必须是非负整数"));
            }
            Self::Boolean if !value.is_boolean() => return Err(format!("{path} 必须是布尔值")),
            Self::NullableText | Self::Choice(_) | Self::Index | Self::Boolean => {}
        }
        Ok(())
    }
}

const fn array(items: &'static Shape, min: Option<usize>, max: Option<usize>) -> Shape {
    Shape::Array { items, min, max }
}

const STRINGS: Shape = array(&Shape::Text, Some(1), None);
const EVENTS: Shape = Shape::Object(&[(
    "events",
    array(
        &Shape::Object(&[
            ("event_id", Shape::Text),
            ("type", Shape::Text),
            ("description", Shape::Text),
            ("participants", array(&Shape::Text, None, None)),
            ("source_span_ids", STRINGS),
        ]),
        Some(1),
        None,
    ),
)]);
const CHARACTERS: Shape = Shape::Object(&[]);
const SPEECH_ENTRY: Shape = Shape::Object(&[("source_event_id", Shape::Text)]);
const SPEECH: Shape = Shape::Object(&[
    ("dialogues", array(&SPEECH_ENTRY, None, None)),
    ("narrations", array(&SPEECH_ENTRY, None, None)),
]);
const VISUAL_ANCHORS: Shape = Shape::Object(&[(
    "scenes",
    array(&Shape::Object(&[("source_event_ids", STRINGS)]), None, None),
)]);
const ITEMS: Shape = Shape::Object(&[(
    "items",
    array(
        &Shape::Object(&[("first_appearance_source_event_id", Shape::Text)]),
        None,
        None,
    ),
)]);
const MOOD: Shape = array(&Shape::Text, Some(3), Some(6));

pub(super) fn validate_stored(preprocessing: &MangaPreprocessingV3) -> Result<(), String> {
    if preprocessing.schema_version != super::MANGA_PREPROCESSING_V3 {
        return Err(format!(
            "schema_version 必须是 {}",
            super::MANGA_PREPROCESSING_V3
        ));
    }
    EVENTS.validate(&preprocessing.source_events, "source_events")?;
    CHARACTERS.validate(&preprocessing.characters, "characters")?;
    SPEECH.validate(&preprocessing.speech, "speech")?;
    VISUAL_ANCHORS.validate(&preprocessing.visual_anchors, "visual_anchors")?;
    ITEMS.validate(&preprocessing.items, "items")?;
    preprocessing.comic_synthesis.validate()
}

pub(super) fn validate_synthesis(
    synthesis: &super::MangaChapterComicSynthesisV1,
) -> Result<(), String> {
    Shape::Text.validate(
        &json!(synthesis.chapter_summary),
        "comic_synthesis.chapter_summary",
    )?;
    MOOD.validate(
        &json!(synthesis.mood_progression),
        "comic_synthesis.mood_progression",
    )
}

fn schema(value: Value) -> Schema {
    value.try_into().expect("static preprocessing schema")
}

pub(super) fn source_events(_: &mut SchemaGenerator) -> Schema {
    schema(EVENTS.schema())
}
pub(super) fn characters(_: &mut SchemaGenerator) -> Schema {
    schema(CHARACTERS.schema())
}
pub(super) fn speech(_: &mut SchemaGenerator) -> Schema {
    schema(SPEECH.schema())
}
pub(super) fn visual_anchors(_: &mut SchemaGenerator) -> Schema {
    schema(VISUAL_ANCHORS.schema())
}
pub(super) fn items(_: &mut SchemaGenerator) -> Schema {
    schema(ITEMS.schema())
}
pub(super) fn mood_progression(_: &mut SchemaGenerator) -> Schema {
    schema(MOOD.schema())
}

const EXTRACTED_CHARACTERS: Shape = Shape::Map(&Shape::ClosedObject(&[
    ("name", Shape::Text),
    ("appearance", Shape::Text),
    ("personality", Shape::Text),
    (
        "role",
        Shape::Choice(&[
            "protagonist",
            "antagonist",
            "supporting",
            "minor",
            "background",
        ]),
    ),
    ("gender", Shape::Choice(&["male", "female", "unknown"])),
    ("age_description", Shape::Text),
    ("source_span_ids", STRINGS),
]));
const EXTRACTED_SPEECH: Shape = Shape::ClosedObject(&[
    (
        "dialogues",
        array(
            &Shape::ClosedObject(&[
                ("index", Shape::Index),
                ("speaker", Shape::Text),
                ("content", Shape::BoundedText(30)),
                ("source_event_id", Shape::Text),
                ("emotion", Shape::Text),
                ("target", Shape::NullableText),
                ("is_internal", Shape::Boolean),
                ("bubble_type", Shape::Choice(&["normal", "thought"])),
            ]),
            None,
            Some(24),
        ),
    ),
    (
        "narrations",
        array(
            &Shape::ClosedObject(&[
                ("index", Shape::Index),
                ("content", Shape::BoundedText(40)),
                ("source_event_id", Shape::Text),
                ("narration_type", Shape::Text),
                ("position", Shape::Text),
            ]),
            None,
            Some(8),
        ),
    ),
]);
const EXTRACTED_VISUAL_ANCHORS: Shape = Shape::ClosedObject(&[(
    "scenes",
    array(
        &Shape::ClosedObject(&[
            ("index", Shape::Index),
            ("location", Shape::Text),
            ("location_en", Shape::Text),
            ("time_of_day", Shape::Text),
            ("atmosphere", Shape::Text),
            ("weather", Shape::NullableText),
            ("lighting", Shape::Text),
            ("indoor_outdoor", Shape::Choice(&["indoor", "outdoor"])),
            ("description", Shape::Text),
            ("source_event_ids", STRINGS),
            ("source_span_ids", STRINGS),
        ]),
        None,
        None,
    ),
)]);
const EXTRACTED_ITEMS: Shape = Shape::ClosedObject(&[(
    "items",
    array(
        &Shape::ClosedObject(&[
            ("name", Shape::Text),
            ("description", Shape::Text),
            ("description_en", Shape::Text),
            ("importance", Shape::Text),
            ("first_appearance_source_event_id", Shape::Text),
            ("visual_features", Shape::Text),
            ("source_span_ids", STRINGS),
        ]),
        None,
        None,
    ),
)]);

pub(super) fn validate_extracted_facts(
    source_events: &Value,
    characters: &Value,
) -> Result<(), String> {
    EVENTS.validate(source_events, "source_events")?;
    EXTRACTED_CHARACTERS.validate(characters, "characters")
}

pub(super) fn validate_extracted_speech(speech: &Value) -> Result<(), String> {
    EXTRACTED_SPEECH.validate(speech, "speech")
}

pub(super) fn validate_extracted_visuals(
    visual_anchors: &Value,
    items: &Value,
) -> Result<(), String> {
    EXTRACTED_VISUAL_ANCHORS.validate(visual_anchors, "visual_anchors")?;
    EXTRACTED_ITEMS.validate(items, "items")
}

pub(super) fn extracted_characters(_: &mut SchemaGenerator) -> Schema {
    schema(EXTRACTED_CHARACTERS.schema())
}

pub(super) fn extracted_speech(_: &mut SchemaGenerator) -> Schema {
    schema(EXTRACTED_SPEECH.schema())
}

pub(super) fn extracted_visual_anchors(_: &mut SchemaGenerator) -> Schema {
    schema(EXTRACTED_VISUAL_ANCHORS.schema())
}

pub(super) fn extracted_items(_: &mut SchemaGenerator) -> Schema {
    schema(EXTRACTED_ITEMS.schema())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json_contract::{OutputSchemaValidator, typed_output_schema};

    #[test]
    fn stored_preprocessing_validator_matches_published_schema() {
        let valid = json!({
            "schema_version": super::super::MANGA_PREPROCESSING_V3,
            "source_events": {"events": [{
                "event_id": "e1", "type": "action", "description": "开门",
                "participants": ["林静"], "source_span_ids": ["p1"], "extra": true,
            }]},
            "characters": {"林静": {"extra": true}},
            "speech": {"dialogues": [{"source_event_id": "e1", "extra": true}], "narrations": []},
            "visual_anchors": {"scenes": [{"source_event_ids": ["e1"]}]},
            "items": {"items": [{"first_appearance_source_event_id": "e1"}]},
            "comic_synthesis": {"chapter_summary": "开门", "mood_progression": ["静", "惊", "安"]},
        });
        let validator =
            OutputSchemaValidator::new(&typed_output_schema::<MangaPreprocessingV3>()).unwrap();
        let check = |value: Value, valid: bool| {
            assert_eq!(validator.validate(&value).is_ok(), valid, "{value}");
            let runtime = serde_json::from_value::<MangaPreprocessingV3>(value.clone())
                .map_err(|error| error.to_string())
                .and_then(|payload| payload.validate());
            assert_eq!(runtime.is_ok(), valid, "{value}");
        };
        check(valid.clone(), true);
        for (path, invalid) in [
            ("/schema_version", json!("old")),
            ("/source_events/events", json!([])),
            ("/source_events/events/0/participants", json!([1])),
            ("/source_events/events/0/description", json!("  \t")),
            ("/source_events/events/0/source_span_ids", json!([])),
            ("/characters", json!([])),
            ("/speech/dialogues", json!([{}])),
            ("/speech/narrations", json!(true)),
            ("/visual_anchors/scenes", json!([{"source_event_ids": []}])),
            ("/items/items", json!([{}])),
            ("/comic_synthesis/mood_progression", json!(["静", "惊"])),
            ("/comic_synthesis/mood_progression/0", json!("\u{00a0}")),
            ("/comic_synthesis/chapter_summary", json!("")),
        ] {
            let mut value = valid.clone();
            *value.pointer_mut(path).unwrap() = invalid;
            check(value, false);
        }
    }
}
