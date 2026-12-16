//! Transport-neutral contracts for stateful A4N workers.
//!
//! Capability sidecars use `a4n-service-protocol`. Stateful workers use this
//! smaller contract so task ownership, fencing, and business payloads do not
//! become part of the capability protocol.

// Bump this whenever the Control/worker HTTP payload changes. The server
// rejects a mixed pair before a stale worker can reach a stricter command
// route with an incompatible payload.
pub const WORKER_SCHEMA_VERSION: u32 = 6;
pub const AGENT_WORKER_AUTH_HEADER: &str = "x-a4n-agent-worker-token";
pub const WORKER_AUTH_HEADER: &str = "x-a4n-worker-token";
pub const WORKER_STREAM_PROTOCOL: &str = "a4n-worker-stream-v1";

pub fn worker_auth_header(worker_name: &str) -> &'static str {
    if worker_name == "agent-worker" {
        AGENT_WORKER_AUTH_HEADER
    } else {
        WORKER_AUTH_HEADER
    }
}

mod capabilities;
mod wire;

pub use capabilities::*;
pub use wire::*;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod wire_tests;
