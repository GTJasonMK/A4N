mod binaries;
mod capabilities;
mod configs;
mod environment;
mod live_clients;
mod specs;

pub(crate) use binaries::sidecar_binary_path as bundled_binary_path;

pub(crate) use capabilities::{RuntimeCapabilities, runtime_capabilities};
pub(crate) use configs::{refresh_installed_services, runtime_service_manager};
pub(super) use specs::sidecar_service_and_url_for_capability;

#[cfg(test)]
mod tests;
