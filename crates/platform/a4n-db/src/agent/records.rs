use a4n_db_models::models::agent::{inbox, run};
use chrono::NaiveDateTime;
use serde_json::Value;

macro_rules! record {
    ($name:ident, $module:ident { $($field:ident: $ty:ty),* $(,)? }) => {
        #[derive(Debug, Clone, PartialEq)]
        pub struct $name {
            $(pub $field: $ty,)*
        }

        impl From<$module::Model> for $name {
            fn from(model: $module::Model) -> Self {
                Self { $($field: model.$field,)* }
            }
        }
    };
}

record!(AgentRunRecord, run {
    id: i64,
    thread_id: i64,
    turn_id: i64,
    root_run_id: Option<i64>,
    parent_run_id: Option<i64>,
    attempt: i32,
    status: String,
    waiting_reason: Option<String>,
    is_active: bool,
    next_execution_sequence: i64,
    budget_json: Value,
    usage_json: Value,
    worker_id: Option<String>,
    lease_token: Option<String>,
    lease_expires_at: Option<NaiveDateTime>,
    next_attempt_at: NaiveDateTime,
    last_error: Option<String>,
    created_at: NaiveDateTime,
    updated_at: NaiveDateTime,
    started_at: Option<NaiveDateTime>,
    completed_at: Option<NaiveDateTime>,
});

record!(AgentInboxRecord, inbox {
    id: i64,
    thread_id: i64,
    turn_id: Option<i64>,
    run_id: Option<i64>,
    source_kind: String,
    source_thread_id: Option<i64>,
    inbox_kind: String,
    delivery_mode: String,
    priority: i32,
    dedupe_key: String,
    content_sha256: String,
    content: String,
    payload_json: Option<Value>,
    status: String,
    available_at: NaiveDateTime,
    claim_token: Option<String>,
    claim_expires_at: Option<NaiveDateTime>,
    created_at: NaiveDateTime,
    claimed_at: Option<NaiveDateTime>,
    consumed_at: Option<NaiveDateTime>,
});

#[cfg(feature = "agent-storage")]
mod worker;
#[cfg(feature = "agent-storage")]
pub use worker::*;
