//! Shared Agent session coordination and tool protocol validation.
//! The independent Agent Worker owns the model loop and execution engine.

pub mod observation;
mod state;
mod tools;
mod value;

pub use observation::{append_tool_observation, is_correctable_tool_error, tool_error_code};
pub use state::AgentRuntimeShared;
pub use tools::{
    collect_argument_chapter_targets, collect_scope_ids, editor_request_for_call,
    ensure_argument_scope, ensure_chapter_scope, ensure_project_scope, parse_arguments,
    should_request_approval, tool_descriptor, tool_result_refs,
};
pub use value::{advance_message_watermark, enum_string, json_u64};

pub const MAX_OBSERVATION_BYTES: usize = 16 * 1024;
