use std::collections::HashSet;

use super::contracts::{PromptLoadPlan, RuntimeCommitPlan};
use crate::registry::PromptRegistry;
use crate::tera_engine::TeraPromptEngine;

impl TeraPromptEngine {
    pub(super) fn commit_load_plan(
        &self,
        registry: PromptRegistry,
        plan: PromptLoadPlan,
        runtime_plan: RuntimeCommitPlan,
    ) {
        let count = plan.prompts.len();
        let skipped = plan.skipped;
        let refreshed = runtime_plan.refreshed;
        let removed = runtime_plan.removed;
        let retained_names = runtime_plan.entries.keys().cloned().collect::<HashSet<_>>();

        {
            let mut originals = self.original_contents.write();
            originals.retain(|name, _| retained_names.contains(name));
            for planned in plan.prompts {
                originals.insert(planned.entry.name.clone(), planned.content);
            }
        }
        self.version_log
            .write()
            .retain(|name, _| retained_names.contains(name));
        *self.entries.write() = runtime_plan.entries;
        *self.registry.write() = registry;
        tracing::info!(
            "已载入默认提示词 {count} 个（跳过已存在 {skipped} 个，刷新元数据 {refreshed} 个，移除退役 {removed} 个）"
        );
    }
}
