mod configuration;
mod foundation;
mod lifecycle;
mod remaining;
mod state;
mod supervision;

use std::sync::{Arc, atomic::AtomicBool};

use configuration::load;
use foundation::start as start_foundation;
use lifecycle::run as run_lifecycle;
use remaining::start as start_remaining;

pub(crate) fn run() -> anyhow::Result<()> {
    #[cfg(feature = "test-embedded-processes")]
    if super::embedded::run_if_requested()?.is_some() {
        return Ok(());
    }
    if onnxruntime_environment_required() {
        configure_onnxruntime_environment()?;
    }
    let shutdown = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    {
        use signal_hook::consts::{SIGINT, SIGTERM};
        signal_hook::flag::register(SIGINT, Arc::clone(&shutdown))?;
        signal_hook::flag::register(SIGTERM, Arc::clone(&shutdown))?;
    }
    let mut config = load()?;
    let workers = start_foundation(&mut config)?;
    let runtime = start_remaining(config, workers)?;
    run_lifecycle(runtime, &shutdown)
}

fn onnxruntime_environment_required() -> bool {
    std::env::var("A4N_RUNTIME_PROFILE")
        .is_ok_and(|value| value.trim().eq_ignore_ascii_case("full"))
}

fn configure_onnxruntime_environment() -> anyhow::Result<()> {
    let bundled_dirs = a4n_config::optional_non_empty_env_path("A4N_SIDECAR_BIN_DIR")?
        .into_iter()
        .collect::<Vec<_>>();
    let library_dir = a4n_config::onnxruntime::library_dir(&bundled_dirs)?;
    let loader_variable = a4n_config::onnxruntime::loader_path_variable();
    let mut loader_paths = vec![library_dir.clone()];
    if let Some(current) = std::env::var_os(loader_variable) {
        loader_paths.extend(std::env::split_paths(&current));
    }
    let loader_path = std::env::join_paths(loader_paths)?;
    // SAFETY: server startup runs before any managed sidecar is spawned.
    unsafe {
        std::env::set_var("A4N_ONNXRUNTIME_ROOT", &library_dir);
        std::env::set_var("ORT_LIB_PATH", &library_dir);
        std::env::set_var("ORT_PREFER_DYNAMIC_LINK", "1");
        std::env::set_var(loader_variable, loader_path);
    }
    Ok(())
}
