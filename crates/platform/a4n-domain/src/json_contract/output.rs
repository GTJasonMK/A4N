use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::OutputSchemaValidator;

pub const CUSTOM_OUTPUT_START: &str = "[A4N_CUSTOM_OUTPUT]";
pub const CUSTOM_OUTPUT_END: &str = "[/A4N_CUSTOM_OUTPUT]";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CustomOutputContract {
    pub schema: Value,
    pub projection: OutputProjection,
}

/// JSON Pointers in array items are relative to the current item.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum OutputProjection {
    Path {
        path: String,
    },
    Object {
        fields: BTreeMap<String, OutputProjection>,
    },
    Array {
        path: String,
        item: Box<OutputProjection>,
    },
    Literal {
        value: Value,
    },
}

impl CustomOutputContract {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema.get("type").and_then(Value::as_str) != Some("object") {
            return Err("自定义输出 Schema 的根类型必须为 object".into());
        }
        if serde_json::to_vec(self)
            .map_err(|error| error.to_string())?
            .len()
            > 100_000
        {
            return Err("自定义输出合同超过 100000 字节".into());
        }
        OutputSchemaValidator::new(&self.schema)?;
        self.projection.validate(0)
    }

    pub fn project(&self, value: &Value) -> Result<Value, String> {
        self.validate()?;
        OutputSchemaValidator::new(&self.schema)?.validate(value)?;
        self.projection.apply(value, 0, &mut (8 * 1024 * 1024))
    }

    pub fn instruction(&self) -> Result<String, String> {
        self.validate()?;
        Ok(format!(
            "{CUSTOM_OUTPUT_START}\n{}\n{CUSTOM_OUTPUT_END}\n本次模型输出使用以上自定义 Schema；模板中的默认输出格式和示例由该 Schema 替换。只输出 schema 规定的完整 JSON，不输出 projection 或映射后的业务对象。projection 由应用在校验后执行，来源及业务约束仍须遵守。",
            serde_json::to_string(self).map_err(|error| error.to_string())?
        ))
    }

    pub fn from_instructions(text: &str) -> Result<Option<Self>, String> {
        let mut remaining = text;
        let mut result = None;
        while let Some((before, after)) = remaining.split_once(CUSTOM_OUTPUT_START) {
            if before.contains(CUSTOM_OUTPUT_END) {
                return Err("自定义输出合同存在多余结束标记".into());
            }
            let (raw, rest) = after
                .split_once(CUSTOM_OUTPUT_END)
                .ok_or("自定义输出合同未闭合")?;
            let contract: Self = serde_json::from_value(
                super::parse_strict_json_value(raw.trim()).map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;
            contract.validate()?;
            if result.as_ref().is_some_and(|current| current != &contract) {
                return Err("同一次模型调用包含冲突的自定义输出合同".into());
            }
            result = Some(contract);
            remaining = rest;
        }
        if remaining.contains(CUSTOM_OUTPUT_END) {
            return Err("自定义输出合同存在多余结束标记".into());
        }
        Ok(result)
    }
}

impl OutputProjection {
    fn validate(&self, depth: usize) -> Result<(), String> {
        if depth > 32 {
            return Err("输出字段映射嵌套超过 32 层".into());
        }
        match self {
            Self::Path { path } | Self::Array { path, .. } => {
                validate_pointer(path)?;
            }
            Self::Object { fields }
                if fields
                    .keys()
                    .any(|key| key.is_empty() || key.chars().any(char::is_control)) =>
            {
                return Err("输出映射字段名不能为空或包含控制字符".into());
            }
            _ => {}
        }
        match self {
            Self::Object { fields } => {
                for projection in fields.values() {
                    projection.validate(depth + 1)?;
                }
            }
            Self::Array { item, .. } => item.validate(depth + 1)?,
            _ => {}
        }
        Ok(())
    }

    fn apply(&self, input: &Value, depth: usize, remaining: &mut usize) -> Result<Value, String> {
        self.validate(depth)?;
        spend(remaining, 16)?;
        match self {
            Self::Path { path } => bounded_clone(pointer(input, path)?, remaining),
            Self::Literal { value } => bounded_clone(value, remaining),
            Self::Object { fields } => fields
                .iter()
                .map(|(key, projection)| {
                    spend(remaining, key.len())?;
                    projection
                        .apply(input, depth + 1, remaining)
                        .map(|value| (key.clone(), value))
                        .map_err(|error| format!("输出映射字段 {key}：{error}"))
                })
                .collect::<Result<serde_json::Map<_, _>, _>>()
                .map(Value::Object),
            Self::Array { path, item } => pointer(input, path)?
                .as_array()
                .ok_or_else(|| format!("输出映射 {path} 必须指向数组"))?
                .iter()
                .enumerate()
                .map(|(index, value)| {
                    item.apply(value, depth + 1, remaining)
                        .map_err(|error| format!("输出映射 {path}[{index}]：{error}"))
                })
                .collect::<Result<Vec<_>, _>>()
                .map(Value::Array),
        }
    }
}

fn spend(remaining: &mut usize, bytes: usize) -> Result<(), String> {
    *remaining = remaining
        .checked_sub(bytes)
        .ok_or("输出映射结果超过 8 MiB 限制")?;
    Ok(())
}

fn bounded_clone(value: &Value, remaining: &mut usize) -> Result<Value, String> {
    spend(
        remaining,
        serde_json::to_vec(value)
            .map_err(|error| error.to_string())?
            .len(),
    )?;
    Ok(value.clone())
}

fn validate_pointer(path: &str) -> Result<(), String> {
    if !path.is_empty() && !path.starts_with('/') {
        return Err("输出映射路径必须为 JSON Pointer（空字符串或以 / 开头）".into());
    }
    let mut chars = path.chars();
    while let Some(ch) = chars.next() {
        if ch == '~' && !matches!(chars.next(), Some('0' | '1')) {
            return Err("JSON Pointer 中 ~ 只能转义为 ~0 或 ~1".into());
        }
    }
    Ok(())
}

fn pointer<'a>(input: &'a Value, path: &str) -> Result<&'a Value, String> {
    input
        .pointer(path)
        .ok_or_else(|| format!("输出映射路径不存在：{path}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn contract() -> CustomOutputContract {
        serde_json::from_value(json!({
            "schema": {"type":"object", "required":["镜头","笔记"], "properties":{
                "镜头":{"type":"array","items":{"type":"object","required":["画面"],"properties":{"画面":{"type":"string"}}}},
                "笔记":{"type":"object","required":["张力"],"properties":{"张力":{"type":"integer","minimum":1}}}
            },"additionalProperties":false},
            "projection":{"kind":"object","fields":{"frames":{"kind":"array","path":"/镜头","item":{"kind":"object","fields":{"frame_prompt":{"kind":"path","path":"/画面"}}}}}}
        })).unwrap()
    }

    #[test]
    fn custom_schema_and_array_projection_preserve_the_original_document() {
        let contract = contract();
        let value = json!({"镜头":[{"画面":"门口"},{"画面":"窗边"}],"笔记":{"张力":3}});
        assert_eq!(
            contract.project(&value).unwrap(),
            json!({"frames":[{"frame_prompt":"门口"},{"frame_prompt":"窗边"}]})
        );
        assert_eq!(value["笔记"]["张力"], 3);
        assert_eq!(
            CustomOutputContract::from_instructions(&contract.instruction().unwrap()).unwrap(),
            Some(contract.clone())
        );
        let mut invalid = value;
        invalid["笔记"]["张力"] = json!("3");
        assert!(contract.project(&invalid).is_err());
    }

    #[test]
    fn invalid_schema_missing_paths_and_ambiguous_instructions_fail_explicitly() {
        let mut contract = contract();
        contract.schema =
            json!({"type":"object","properties":{"x":{"$ref":"https://example.test/schema"}}});
        assert!(contract.validate().is_err());
        contract.schema = json!({"type":"object"});
        assert!(
            contract
                .project(&json!({}))
                .unwrap_err()
                .contains("路径不存在")
        );
        contract.projection = OutputProjection::Path { path: "x".into() };
        assert!(contract.validate().is_err());
        contract.projection = OutputProjection::Path { path: "/~2".into() };
        assert!(contract.validate().is_err());
        assert!(CustomOutputContract::from_instructions(CUSTOM_OUTPUT_START).is_err());
        let first = super::tests::contract().instruction().unwrap();
        contract.projection = OutputProjection::Literal { value: json!({}) };
        assert!(
            CustomOutputContract::from_instructions(&(first + &contract.instruction().unwrap()))
                .is_err()
        );
    }

    #[test]
    fn repeated_large_values_cannot_expand_a_small_mapping_without_a_bound() {
        let contract = CustomOutputContract {
            schema: json!({"type":"object"}),
            projection: OutputProjection::Object {
                fields: (0..20)
                    .map(|index| {
                        (
                            format!("copy{index}"),
                            OutputProjection::Path {
                                path: "/payload".into(),
                            },
                        )
                    })
                    .collect(),
            },
        };
        assert!(
            contract
                .project(&json!({"payload":"x".repeat(500_000)}))
                .unwrap_err()
                .contains("8 MiB")
        );
    }
}
