use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use schemars::JsonSchema;
use serde::de::Visitor;
use serde::{Deserialize, Serialize};

pub const GALGAME_STORY_GRAPH_SCHEMA_VERSION: &str = "galgame_story_graph_v1";
pub const GALGAME_RUNTIME_MAX_STEPS: u32 = 10_000;

mod i64_as_decimal_string {
    use super::*;

    pub fn serialize<S>(value: &i64, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&value.to_string())
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<i64, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct I64Visitor;

        impl Visitor<'_> for I64Visitor {
            type Value = i64;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an i64 decimal string or legacy JSON integer")
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                value
                    .parse::<i64>()
                    .map_err(|_| E::custom("必须是有效的 i64 十进制整数"))
            }

            fn visit_string<E>(self, value: String) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                self.visit_str(&value)
            }

            fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                Ok(value)
            }

            fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                i64::try_from(value).map_err(|_| E::custom("整数超出 i64 范围"))
            }
        }

        deserializer.deserialize_any(I64Visitor)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StoryNodeKind {
    Narrative,
    Choice,
    Fork,
    Join,
    LoopEntry,
    LoopExit,
    ChapterBoundary,
    Terminal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StoryEdgeKind {
    Sequence,
    Choice,
    LoopBack,
    ChapterTransition,
    Interrupt,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StoryValue {
    Bool(bool),
    Int(
        #[serde(with = "i64_as_decimal_string")]
        #[schemars(with = "String")]
        i64,
    ),
    String(String),
    Enum(String),
}

impl StoryValue {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Bool(_) => "bool",
            Self::Int(_) => "int",
            Self::String(_) => "string",
            Self::Enum(_) => "enum",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StoryExpression {
    True,
    False,
    Variable(String),
    Constant(StoryValue),
    Not(Box<Self>),
    All(Vec<Self>),
    Any(Vec<Self>),
    Equals(Box<Self>, Box<Self>),
    NotEquals(Box<Self>, Box<Self>),
    GreaterThan(Box<Self>, Box<Self>),
    LessThan(Box<Self>, Box<Self>),
    HasKnowledge(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StoryStateOperation {
    Set {
        key: String,
        value: StoryValue,
    },
    Increment {
        key: String,
        #[serde(with = "i64_as_decimal_string")]
        #[schemars(with = "String")]
        amount: i64,
    },
    AddKnowledge {
        key: String,
    },
    RemoveKnowledge {
        key: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StoryStateVariable {
    pub key: String,
    pub value_kind: String,
    pub default_value: StoryValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StorySourceRef {
    pub root_project_id: i64,
    pub source_snapshot_id: i64,
    pub source_snapshot_chapter_id: i64,
    pub source_chapter_id: Option<i64>,
    pub source_span_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StoryNarrativeLine {
    pub id: String,
    pub display_order: i32,
    pub line_type: String,
    pub speaker_profile_id: Option<i64>,
    pub text: String,
    pub presentation: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StoryNode {
    pub id: String,
    pub kind: StoryNodeKind,
    pub title: String,
    pub summary: String,
    pub primary_source: Option<StorySourceRef>,
    pub source_refs: Vec<StorySourceRef>,
    pub lines: Vec<StoryNarrativeLine>,
    pub state_before: BTreeMap<String, StoryValue>,
    pub state_after: BTreeMap<String, StoryValue>,
    pub state_operations: Vec<StoryStateOperation>,
    pub media_intents: Vec<serde_json::Value>,
    pub layout_x: f64,
    pub layout_y: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StoryEdge {
    pub id: String,
    pub from_node_id: String,
    pub to_node_id: String,
    pub from_port: String,
    pub to_port: String,
    pub kind: StoryEdgeKind,
    pub branch_group_id: Option<String>,
    pub guard: Option<StoryExpression>,
    pub state_operations: Vec<StoryStateOperation>,
    pub display_order: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StoryBranchOption {
    pub id: String,
    pub label: String,
    pub edge_id: String,
    pub condition: Option<StoryExpression>,
    pub state_operations: Vec<StoryStateOperation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StoryBranchGroup {
    pub id: String,
    pub fork_node_id: String,
    pub options: Vec<StoryBranchOption>,
    pub join_node_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StoryLoopGroup {
    pub id: String,
    pub entry_node_id: String,
    pub body_exit_node_id: String,
    pub back_edge_id: String,
    pub back_to_node_id: String,
    pub exit_node_id: String,
    pub guard: StoryExpression,
    pub state_operations: Vec<StoryStateOperation>,
    pub max_iterations: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StoryGraph {
    pub schema_version: String,
    pub id: String,
    pub project_id: i64,
    pub source_snapshot_id: i64,
    pub revision: i64,
    pub entry_node_id: String,
    pub terminal_node_ids: Vec<String>,
    pub nodes: Vec<StoryNode>,
    pub edges: Vec<StoryEdge>,
    pub branch_groups: Vec<StoryBranchGroup>,
    pub loop_groups: Vec<StoryLoopGroup>,
    pub state_variables: Vec<StoryStateVariable>,
}

impl StoryGraph {
    pub fn outgoing_edges(&self, node_id: &str) -> Vec<&StoryEdge> {
        self.edges
            .iter()
            .filter(|edge| edge.from_node_id == node_id)
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StoryRuntimeState {
    pub graph_id: String,
    pub graph_revision: i64,
    pub current_node_id: String,
    pub variables: BTreeMap<String, StoryValue>,
    pub player_knowledge: BTreeSet<String>,
    pub visited_counts: BTreeMap<String, u32>,
    pub loop_stack: Vec<String>,
    #[serde(default)]
    pub loop_iterations: BTreeMap<String, u32>,
    pub step_index: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn story_integer_uses_exact_decimal_wire_values_and_reads_legacy_numbers() {
        let value = StoryValue::Int(i64::MAX);
        let serialized = serde_json::to_string(&value).unwrap();

        assert_eq!(serialized, r#"{"int":"9223372036854775807"}"#);
        assert_eq!(
            serde_json::from_str::<StoryValue>(&serialized).unwrap(),
            value
        );
        assert_eq!(
            serde_json::from_str::<StoryValue>(r#"{"int":9223372036854775807}"#).unwrap(),
            value,
        );
    }

    #[test]
    fn story_integer_rejects_empty_and_out_of_range_decimal_strings() {
        for serialized in [
            r#"{"int":""}"#,
            r#"{"int":"9223372036854775808"}"#,
            r#"{"int":"-9223372036854775809"}"#,
        ] {
            assert!(serde_json::from_str::<StoryValue>(serialized).is_err());
        }
    }

    #[test]
    fn increment_amount_uses_an_exact_decimal_wire_value() {
        let operation = StoryStateOperation::Increment {
            key: "score".into(),
            amount: i64::MAX,
        };

        assert_eq!(
            serde_json::to_string(&operation).unwrap(),
            r#"{"increment":{"key":"score","amount":"9223372036854775807"}}"#,
        );
        assert_eq!(
            serde_json::from_str::<StoryStateOperation>(
                r#"{"increment":{"key":"score","amount":"9223372036854775807"}}"#,
            )
            .unwrap(),
            operation,
        );
        assert_eq!(
            serde_json::from_str::<StoryStateOperation>(
                r#"{"increment":{"key":"score","amount":9223372036854775807}}"#,
            )
            .unwrap(),
            operation,
        );
    }
}
