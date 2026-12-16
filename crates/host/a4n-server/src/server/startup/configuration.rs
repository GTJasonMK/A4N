use super::super::*;
use super::state::StartupConfig;
use std::collections::HashSet;

pub(crate) fn load() -> anyhow::Result<StartupConfig> {
    let web_addr = a4n_config::web_listen_addr()?;
    let control_addr = a4n_config::control_listen_addr()?;
    let selected_workers = selected_worker_names()?;
    let workers = catalog_worker_specs(control_addr, selected_workers.as_ref())?;
    let control_binary = control_binary()?;
    let edge_binary = edge_binary()?;
    let reload_marker = reload_marker_path();
    Ok(StartupConfig {
        web_addr,
        control_addr,
        workers,
        control_fingerprint: binary_fingerprint(&control_binary)?,
        edge_fingerprint: binary_fingerprint(&edge_binary)?,
        reload_marker_fingerprint: optional_binary_fingerprint(reload_marker.as_deref())?,
        control_binary,
        edge_binary,
        reload_marker,
    })
}

fn selected_worker_names() -> anyhow::Result<Option<HashSet<String>>> {
    let config = a4n_config::app_config_from_env()?;
    let mut selected =
        a4n_process_catalog::selected_worker_names_for_installation(&config.data_dir)
            .map_err(|error| anyhow::anyhow!("release manifest Worker 选择无效: {error}"))?;
    let core = a4n_process_catalog::resolve_capability_package_set(&[])
        .map_err(anyhow::Error::msg)?
        .workers
        .into_iter()
        .collect::<HashSet<_>>();
    selected
        .get_or_insert_with(|| core.clone())
        .retain(|name| core.contains(name));
    Ok(selected)
}
