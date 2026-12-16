mod model;
mod policy;
mod registry;
pub const COMMAND_BODY_LIMIT_BYTES: usize = 32 * 1024 * 1024;
#[cfg(any(test, feature = "generate-command-schemas"))]
mod schemas;

#[cfg(test)]
mod tests;

pub use model::{
    AgentCommandPolicy, COMMAND_MANIFEST_VERSION, CommandAdmission, CommandDescriptor,
    CommandManifest, HOST_IDENTITY, RUNTIME_EQUIVALENTS, RuntimeConfigPolicy, RuntimeEquivalent,
};
#[cfg(feature = "generate-command-schemas")]
pub use registry::generate_command_schemas;
pub use registry::{
    API_COMMANDS, capabilities, command_admission, command_descriptor, command_manifest,
    command_runtime_config_policy, describe, is_destructive, list,
};
