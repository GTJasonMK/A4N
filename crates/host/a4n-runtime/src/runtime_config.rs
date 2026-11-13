mod access;
mod redaction;
mod scope;

pub use a4n_api_contract::runtime_config::RuntimeConfigSnapshot;
pub use access::{current_snapshot, current_user_id, uses_client_desktop_embedding};
pub(crate) use redaction::redacted_current_snapshot_value;
pub(crate) use scope::inherit_runtime_context;
pub use scope::{request_scope, scope, snapshot_from_args};

#[cfg(test)]
mod tests;
