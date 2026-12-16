//! Immutable creative documents and stable field references shared across boundaries.

use std::collections::{BTreeMap, HashSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::json_contract::OutputSchemaValidator;

const FIELD_ID: &str = "x-a4n-field-id";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ContentSchemaDefinition {
    pub schema: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ContentSchemaRevision {
    pub producer: String,
    pub revision: String,
    pub definition: ContentSchemaDefinition,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ContentDocument {
    pub schema: ContentSchemaRevision,
    pub data: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ContentDocumentDraft {
    pub producer: String,
    pub schema: Value,
    pub data: Value,
}

impl ContentDocumentDraft {
    pub fn compile(self) -> Result<ContentDocument, String> {
        ContentDocument::new(
            ContentSchemaRevision::new(self.producer, ContentSchemaDefinition::new(self.schema)?)?,
            self.data,
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ContentDocumentRecord {
    pub id: i64,
    pub project_id: i64,
    pub scope_key: String,
    pub revision: i64,
    pub workflow_run_id: Option<i64>,
    pub call_key: String,
    pub chapter_id: Option<i64>,
    pub document: ContentDocument,
    pub created_at: String,
    pub retired_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ContentDocumentSummary {
    pub id: i64,
    pub project_id: i64,
    pub producer: String,
    pub scope_key: String,
    pub revision: i64,
    pub schema_revision: String,
    pub call_key: String,
    pub chapter_id: Option<i64>,
    pub created_at: String,
    pub retired_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ContentFieldBinding {
    pub variable: String,
    pub producer: String,
    pub field_id: Option<String>,
    pub required: bool,
    #[serde(default)]
    pub document_id: Option<i64>,
    #[serde(default)]
    pub chapter_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum FieldPath {
    Property(String),
    Item,
}

impl ContentSchemaDefinition {
    pub fn new(schema: Value) -> Result<Self, String> {
        if serde_json::to_vec(&schema)
            .map_err(|error| error.to_string())?
            .len()
            > 100_000
        {
            return Err("创作内容 Schema 不能超过 100000 字节".into());
        }
        let root = schema.clone();
        let mut schema = expand_references(&schema, &root, &mut Vec::new(), 0, &mut 100_000)?;
        assign_field_ids(&mut schema, &mut Vec::new(), 0)?;
        let result = Self { schema };
        result.validate()?;
        Ok(result)
    }

    pub fn validate(&self) -> Result<(), String> {
        if serde_json::to_vec(&self.schema)
            .map_err(|error| error.to_string())?
            .len()
            > 100_000
        {
            return Err("创作内容 Schema 不能超过 100000 字节".into());
        }
        OutputSchemaValidator::new(&self.schema)?;
        self.field_paths()?;
        Ok(())
    }

    pub fn field_ids(&self) -> Result<Vec<String>, String> {
        Ok(self.field_paths()?.into_keys().collect())
    }

    fn field_paths(&self) -> Result<BTreeMap<String, Vec<FieldPath>>, String> {
        let mut fields = BTreeMap::new();
        visit_schema(&self.schema, &mut Vec::new(), 0, &mut |schema, path| {
            let Some(id) = schema.get(FIELD_ID) else {
                return Ok(());
            };
            let id = id.as_str().ok_or("创作字段 ID 必须为字符串")?;
            crate::prompt::validate_key(id, "创作字段 ID")?;
            if fields.get(id).is_some_and(|previous| previous != path) {
                return Err(format!("创作字段 ID 重复：{id}"));
            }
            fields.insert(id.to_owned(), path.to_vec());
            Ok(())
        })?;
        if fields.len() > 2048 {
            return Err("创作内容最多定义 2048 个字段".into());
        }
        Ok(fields)
    }
}

impl ContentSchemaRevision {
    pub fn new(producer: String, definition: ContentSchemaDefinition) -> Result<Self, String> {
        crate::prompt::validate_key(&producer, "创作内容来源")?;
        definition.validate()?;
        let source =
            serde_json_canonicalizer::to_string(&definition).map_err(|error| error.to_string())?;
        Ok(Self {
            producer,
            revision: crate::source_text_hash(&source),
            definition,
        })
    }

    pub fn validate(&self) -> Result<(), String> {
        if Self::new(self.producer.clone(), self.definition.clone())?.revision != self.revision {
            return Err("创作内容 Schema 版本与定义不一致".into());
        }
        Ok(())
    }
}

impl ContentDocument {
    pub fn new(schema: ContentSchemaRevision, data: Value) -> Result<Self, String> {
        schema.validate()?;
        OutputSchemaValidator::new(&schema.definition.schema)?.validate(&data)?;
        if serde_json::to_vec(&data)
            .map_err(|error| error.to_string())?
            .len()
            > 8 * 1024 * 1024
        {
            return Err("创作内容不能超过 8 MiB".into());
        }
        Ok(Self { schema, data })
    }

    pub fn field(&self, id: &str) -> Result<Value, String> {
        self.schema.validate()?;
        let paths = self.schema.definition.field_paths()?;
        let path = paths
            .get(id)
            .ok_or_else(|| format!("创作内容 Schema 中没有字段：{id}"))?;
        read_field(&self.data, path).map_err(|error| format!("读取创作字段 {id} 失败：{error}"))
    }
}

impl ContentFieldBinding {
    pub fn validate_all(bindings: &[Self]) -> Result<(), String> {
        let mut variables = HashSet::new();
        for binding in bindings {
            if binding.variable.is_empty()
                || binding.variable.len() > 120
                || !binding.variable.bytes().enumerate().all(|(index, byte)| {
                    byte == b'_'
                        || byte.is_ascii_alphabetic()
                        || (index > 0 && byte.is_ascii_digit())
                })
            {
                return Err("资料绑定变量须为有效变量名".into());
            }
            if !variables.insert(&binding.variable) {
                return Err(format!("资料绑定变量重复：{}", binding.variable));
            }
            crate::prompt::validate_key(&binding.producer, "资料绑定来源")?;
            if let Some(id) = &binding.field_id {
                crate::prompt::validate_key(id, "资料绑定字段")?;
            }
            if binding.document_id.is_some_and(|id| id <= 0)
                || binding.chapter_id.is_some_and(|id| id <= 0)
                || (binding.document_id.is_some() && binding.chapter_id.is_some())
            {
                return Err("资料绑定可以指定一个成果版本或一个章节，ID 必须为正整数".into());
            }
        }
        Ok(())
    }
}

fn read_field(value: &Value, path: &[FieldPath]) -> Result<Value, String> {
    match path.split_first() {
        None => Ok(value.clone()),
        Some((FieldPath::Property(key), rest)) => read_field(
            value.get(key).ok_or_else(|| format!("字段不存在：{key}"))?,
            rest,
        ),
        Some((FieldPath::Item, rest)) => value
            .as_array()
            .ok_or("预期为数组")?
            .iter()
            .enumerate()
            .map(|(index, item)| {
                read_field(item, rest).map_err(|error| format!("数组第 {index} 项：{error}"))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
    }
}

fn visit_schema(
    schema: &Value,
    path: &mut Vec<FieldPath>,
    depth: usize,
    visit: &mut impl FnMut(&Value, &[FieldPath]) -> Result<(), String>,
) -> Result<(), String> {
    if depth > 32 {
        return Err("创作内容 Schema 嵌套超过 32 层".into());
    }
    visit(schema, path)?;
    if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
        for (key, field) in properties {
            path.push(FieldPath::Property(key.clone()));
            visit_schema(field, path, depth + 1, visit)?;
            path.pop();
        }
    }
    if let Some(items) = schema.get("items").filter(|items| items.is_object()) {
        path.push(FieldPath::Item);
        visit_schema(items, path, depth + 1, visit)?;
        path.pop();
    }
    for keyword in ["allOf", "anyOf", "oneOf"] {
        if let Some(branches) = schema.get(keyword).and_then(Value::as_array) {
            for branch in branches {
                visit_schema(branch, path, depth + 1, visit)?;
            }
        }
    }
    Ok(())
}

fn assign_field_ids(
    schema: &mut Value,
    path: &mut Vec<String>,
    depth: usize,
) -> Result<(), String> {
    if depth > 32 {
        return Err("创作内容 Schema 嵌套超过 32 层".into());
    }
    if !path.is_empty()
        && let Some(object) = schema.as_object_mut()
    {
        object.entry(FIELD_ID).or_insert_with(|| {
            Value::String(format!(
                "field_{}",
                &crate::source_text_hash(&serde_json::to_string(path).expect("string path"))[..20]
            ))
        });
    }
    if let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        for (key, field) in properties {
            path.push(format!("property:{key}"));
            assign_field_ids(field, path, depth + 1)?;
            path.pop();
        }
    }
    if let Some(items) = schema.get_mut("items").filter(|items| items.is_object()) {
        path.push("[]".into());
        assign_field_ids(items, path, depth + 1)?;
        path.pop();
    }
    for keyword in ["allOf", "anyOf", "oneOf"] {
        if let Some(branches) = schema.get_mut(keyword).and_then(Value::as_array_mut) {
            for branch in branches {
                assign_field_ids(branch, path, depth + 1)?;
            }
        }
    }
    Ok(())
}

fn expand_references(
    schema: &Value,
    root: &Value,
    references: &mut Vec<String>,
    depth: usize,
    remaining: &mut usize,
) -> Result<Value, String> {
    if depth > 64 {
        return Err("创作内容 Schema 引用超过 64 层".into());
    }
    spend_schema(remaining, 2)?;
    match schema {
        Value::Object(object) => {
            let mut referenced = None;
            if let Some(reference) = object.get("$ref") {
                let reference = reference.as_str().ok_or("Schema 引用必须为字符串")?;
                if !reference.starts_with("#/") || references.iter().any(|value| value == reference)
                {
                    return Err("创作字段不支持外部或递归 Schema 引用".into());
                }
                let target = root
                    .pointer(&reference[1..])
                    .ok_or_else(|| format!("Schema 引用不存在：{reference}"))?;
                references.push(reference.to_owned());
                referenced = Some(expand_references(
                    target,
                    root,
                    references,
                    depth + 1,
                    remaining,
                )?);
                references.pop();
            }
            let mut expanded = serde_json::Map::new();
            for (key, value) in object {
                if key == "$defs" || key == "definitions" || key == "$ref" {
                    continue;
                }
                spend_schema(remaining, key.len() + 4)?;
                // Only schema-bearing keywords contain schemas; examples and const are opaque data.
                let value = if matches!(key.as_str(), "properties" | "patternProperties") {
                    Value::Object(
                        value
                            .as_object()
                            .ok_or("Schema properties 必须为对象")?
                            .iter()
                            .map(|(name, schema)| {
                                expand_references(schema, root, references, depth + 1, remaining)
                                    .map(|value| (name.clone(), value))
                            })
                            .collect::<Result<_, _>>()?,
                    )
                } else if matches!(
                    key.as_str(),
                    "items"
                        | "additionalProperties"
                        | "contains"
                        | "if"
                        | "then"
                        | "else"
                        | "not"
                        | "allOf"
                        | "anyOf"
                        | "oneOf"
                        | "prefixItems"
                ) {
                    expand_references(value, root, references, depth + 1, remaining)?
                } else {
                    spend_schema(
                        remaining,
                        serde_json::to_vec(value)
                            .map_err(|error| error.to_string())?
                            .len(),
                    )?;
                    value.clone()
                };
                expanded.insert(key.clone(), value);
            }
            if let Some(referenced) = referenced {
                if expanded.is_empty() {
                    return Ok(referenced);
                }
                let id = expanded.remove(FIELD_ID);
                let mut combined =
                    serde_json::json!({"allOf":[referenced, Value::Object(expanded)]});
                if let Some(id) = id {
                    combined[FIELD_ID] = id;
                }
                return Ok(combined);
            }
            Ok(Value::Object(expanded))
        }
        Value::Array(items) => items
            .iter()
            .map(|item| expand_references(item, root, references, depth + 1, remaining))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        other => Ok(other.clone()),
    }
}

fn spend_schema(remaining: &mut usize, bytes: usize) -> Result<(), String> {
    *remaining = remaining
        .checked_sub(bytes)
        .ok_or("展开后的创作内容 Schema 超过 100000 字节")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn field_ids_survive_renaming_nesting_and_array_reads_while_history_stays_unchanged() {
        let original = ContentSchemaDefinition::new(json!({"type":"object","properties":{"notes":{"type":"array","items":{"type":"object","properties":{"tone":{"type":"string"}}}}}})).unwrap();
        let id = original
            .schema
            .pointer("/properties/notes/items/properties/tone/x-a4n-field-id")
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned();
        let old = ContentDocument::new(
            ContentSchemaRevision::new("writing".into(), original.clone()).unwrap(),
            json!({"notes":[{"tone":"克制"}]}),
        )
        .unwrap();
        let mut renamed = original;
        let tone = renamed.schema["properties"]["notes"]["items"]["properties"]
            .as_object_mut()
            .unwrap()
            .remove("tone")
            .unwrap();
        renamed.schema["properties"]["notes"]["items"]["properties"]["情绪"] = tone;
        let new = ContentDocument::new(
            ContentSchemaRevision::new("writing".into(), renamed).unwrap(),
            json!({"notes":[{"情绪":"急切"},{"情绪":"平静"}]}),
        )
        .unwrap();
        assert_ne!(old.schema.revision, new.schema.revision);
        assert_eq!(old.field(&id).unwrap(), json!(["克制"]));
        assert_eq!(new.field(&id).unwrap(), json!(["急切", "平静"]));
        let mut corrupt = new;
        corrupt.schema.definition.schema["type"] = json!("array");
        assert!(corrupt.field(&id).is_err());
    }

    #[test]
    fn local_refs_are_expanded_but_example_data_is_never_treated_as_schema() {
        let schema = ContentSchemaDefinition::new(json!({"type":"object","$defs":{"Text":{"type":"string"}},"properties":{"a":{"$ref":"#/$defs/Text"},"b":{"$ref":"#/$defs/Text"}},"examples":[{"$ref":"untrusted data"}]})).unwrap();
        assert_eq!(schema.schema["properties"]["a"]["type"], "string");
        assert_ne!(
            schema.schema["properties"]["a"][FIELD_ID],
            schema.schema["properties"]["b"][FIELD_ID]
        );
        assert_eq!(schema.schema["examples"][0]["$ref"], "untrusted data");
        assert!(
            ContentSchemaDefinition::new(json!({"$ref":"https://invalid.test/schema"})).is_err()
        );
        assert!(
            ContentSchemaDefinition::new(
                json!({"$defs":{"Loop":{"$ref":"#/$defs/Loop"}},"$ref":"#/$defs/Loop"})
            )
            .is_err()
        );
    }
}
