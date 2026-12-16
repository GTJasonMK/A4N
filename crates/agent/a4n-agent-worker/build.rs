use std::{env, fs, path::PathBuf};

use serde::Deserialize;

#[derive(Deserialize)]
struct WorkerEntry {
    name: String,
    capability_version: String,
    capabilities: Vec<String>,
}

fn main() {
    const CATALOG: &str = "../../process/a4n-process-catalog/worker-catalog.json";
    println!("cargo::rerun-if-changed={CATALOG}");

    let catalog = fs::read(CATALOG).expect("read stateful Worker catalog");
    let entries: Vec<WorkerEntry> = serde_json::from_slice(&catalog).expect("parse Worker catalog");
    let mut agents = entries
        .into_iter()
        .filter(|entry| entry.name == "agent-worker");
    let agent = agents
        .next()
        .expect("Worker catalog must declare Agent Worker");
    assert!(agents.next().is_none(), "duplicate Agent Worker entry");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo build output directory"));
    let capabilities = format!(
        "const AGENT_CAPABILITY_VERSION: &str = {:?};\nconst AGENT_CAPABILITIES: &[&str] = &{:?};\n",
        agent.capability_version, agent.capabilities
    );
    fs::write(out_dir.join("agent_capabilities.rs"), capabilities)
        .expect("write Agent Worker capabilities");
}
