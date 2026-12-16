mod operations;
mod protocols;
mod requests;
mod runtime;

pub use operations::*;
pub use protocols::*;
pub use requests::*;
pub use runtime::*;

pub const AGENT_RUN_OPERATION: &str = "agent.run";
pub const AGENT_HOST_COMMAND_OPERATION: &str = "agent.host_command";

#[cfg(test)]
mod tests;
