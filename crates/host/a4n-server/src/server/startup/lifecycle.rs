use super::super::*;
use super::state::Runtime;
use super::supervision::run as supervise;
use std::sync::atomic::AtomicBool;

pub(crate) fn run(mut runtime: Runtime, shutdown: &AtomicBool) -> anyhow::Result<()> {
    let supervision_result = supervise(&mut runtime, shutdown);
    let mut failures = Vec::new();
    if let Err(error) = supervision_result {
        failures.push(format!("Worker supervision: {error:#}"));
    }
    for (name, result) in [
        ("Edge", stop_child(&mut runtime.edge)),
        ("Control", stop_child(&mut runtime.control)),
    ] {
        if let Err(error) = result {
            failures.push(format!("{name}: {error:#}"));
        }
    }
    for (name, result) in stop_managed_workers(&mut runtime.workers) {
        if let Err(error) = result {
            failures.push(format!("{name}: {error:#}"));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        anyhow::bail!(failures.join("；"))
    }
}
