use a4n_api_contract::runtime_config::RuntimeConfigSnapshot;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use tokio::sync::{Mutex, RwLock};
use tokio_util::sync::CancellationToken;

mod cancellation;
mod snapshot;
use cancellation::is_descendant;

#[derive(Clone)]
pub struct AgentRuntimeShared {
    pub(crate) agent_admission: Arc<Mutex<()>>,
    pub(crate) runs: Arc<RwLock<HashMap<i64, AgentRuntimeEntry>>>,
}

#[derive(Default)]
pub(crate) struct AgentRuntimeEntry {
    pub(crate) parent_run_id: Option<i64>,
    pub(crate) snapshot: Option<RuntimeConfigSnapshot>,
    pub(crate) cancellation: Option<CancellationToken>,
    pub(crate) finished: bool,
}

impl AgentRuntimeShared {
    pub async fn clear(&self) {
        self.runs.write().await.clear();
    }
    pub fn new() -> Self {
        Self {
            agent_admission: Arc::new(Mutex::new(())),
            runs: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub async fn lock_agent_admission(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.agent_admission.lock().await
    }
}

/// Keep lineage while descendants need it, even when an intermediate Run is
/// waiting without a task or a configuration snapshot in this process.
pub(super) fn prune_finished(runs: &mut HashMap<i64, AgentRuntimeEntry>) {
    loop {
        let parents = runs
            .values()
            .filter_map(|run| run.parent_run_id)
            .collect::<HashSet<_>>();
        let before = runs.len();
        runs.retain(|id, run| {
            !run.finished
                || run.cancellation.is_some()
                || run.snapshot.is_some()
                || parents.contains(id)
        });
        if runs.len() == before {
            break;
        }
    }
}

impl Default for AgentRuntimeShared {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::AgentRuntimeShared;

    #[tokio::test]
    async fn cancelling_run_tree_only_cancels_descendants() {
        let shared = AgentRuntimeShared::new();
        let root = shared.register_agent_run_cancellation(10, None).await;
        let child = shared.register_agent_run_cancellation(11, Some(10)).await;
        let grandchild = shared.register_agent_run_cancellation(12, Some(11)).await;
        let sibling = shared.register_agent_run_cancellation(20, None).await;
        shared.unregister_agent_run_cancellation(11).await;
        shared.cancel_agent_run_tree(10).await;
        assert!(root.is_cancelled());
        assert!(!child.is_cancelled());
        assert!(grandchild.is_cancelled());
        assert!(!sibling.is_cancelled());
        shared.remove_agent_runtime_snapshot_tree(10).await;
        shared.unregister_agent_run_cancellation(10).await;
        shared.unregister_agent_run_cancellation(12).await;
        assert_eq!(shared.runs.read().await.len(), 1);
    }
}
