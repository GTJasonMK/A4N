use std::collections::HashMap;

use a4n_db::source_sync::RESOLVED_BY_REGENERATE_SCENE_ACTION;
use a4n_domain::source_sync::{
    SourceSyncChangeKind, SourceSyncConflictSeverity, SourceSyncConflictStatus,
    SourceSyncLocalStateKind, SourceSyncResolutionStrategy,
};

use super::super::super::ProjectFamilyPackage;
use super::super::contracts::SourceSyncReferenceSets;
use super::super::decision::validate_source_sync_decision_payload;
use super::super::json::validate_json_object_keys;
use super::super::references::{
    validate_source_sync_conflict_json_refs, validate_source_sync_conflict_regenerate_scene_target,
    validate_source_sync_conflict_target_ref,
};
use super::super::rules::{
    is_valid_source_sync_conflict_target_ref, validate_source_sync_conflict_run_context,
};

pub(super) fn validate_source_sync_conflicts(
    package: &ProjectFamilyPackage,
    refs: &SourceSyncReferenceSets,
    runs: &HashMap<i64, &a4n_domain::project::ProjectFamilySourceSyncRunRecord>,
) -> Result<(), String> {
    for conflict in &package.source_sync_conflicts {
        ensure_package!(
            is_valid_source_sync_conflict_target_ref(
                &conflict.conflict_scope,
                &conflict.target_kind,
            ),
            "项目族导入包源同步冲突目标类型组合无效: source_sync_conflict_id={}, conflict_scope={}, target_kind={}",
            conflict.id,
            conflict.conflict_scope,
            conflict.target_kind
        );
        ensure_package!(
            SourceSyncChangeKind::parse(&conflict.source_change_kind).is_some(),
            "项目族导入包源同步冲突源变更类型无效: source_sync_conflict_id={}, source_change_kind={}",
            conflict.id,
            conflict.source_change_kind
        );
        ensure_package!(
            SourceSyncLocalStateKind::parse(&conflict.local_state_kind).is_some(),
            "项目族导入包源同步冲突本地状态类型无效: source_sync_conflict_id={}, local_state_kind={}",
            conflict.id,
            conflict.local_state_kind
        );
        ensure_package!(
            SourceSyncConflictSeverity::parse(&conflict.severity).is_some(),
            "项目族导入包源同步冲突严重级别无效: source_sync_conflict_id={}, severity={}",
            conflict.id,
            conflict.severity
        );
        let status = SourceSyncConflictStatus::parse(&conflict.status).ok_or_else(|| {
            format!(
                "项目族导入包源同步冲突状态无效: source_sync_conflict_id={}, status={}",
                conflict.id, conflict.status
            )
        })?;
        if let Some(strategy) = &conflict.resolution_strategy
            && SourceSyncResolutionStrategy::parse(strategy).is_none()
        {
            return Err(format!(
                "项目族导入包源同步冲突解决策略无效: source_sync_conflict_id={}, resolution_strategy={}",
                conflict.id, strategy
            ));
        }
        ensure_package!(
            conflict.source_summary_json.is_object(),
            "项目族导入包源同步冲突源摘要必须是 JSON 对象: source_sync_conflict_id={}",
            conflict.id
        );
        ensure_package!(
            conflict.local_summary_json.is_object(),
            "项目族导入包源同步冲突本地摘要必须是 JSON 对象: source_sync_conflict_id={}",
            conflict.id
        );
        ensure_package!(
            conflict.affected_refs_json.is_object(),
            "项目族导入包源同步冲突影响引用必须是 JSON 对象: source_sync_conflict_id={}",
            conflict.id
        );
        ensure_package!(
            conflict.target_id > 0,
            "源同步冲突 target_id 必须是正整数: {}",
            conflict.id
        );
        if let Some(decision) = &conflict.decision_json {
            ensure_package!(
                decision.is_object(),
                "源同步冲突 decision_json 必须是对象: {}",
                conflict.id
            );
        }
        match status {
            SourceSyncConflictStatus::Pending
                if conflict.resolution_strategy.is_some()
                    || conflict.decision_json.is_some()
                    || conflict.resolved_at.is_some() =>
            {
                return Err(format!(
                    "项目族导入包待处理源同步冲突不能包含解决结果: source_sync_conflict_id={}",
                    conflict.id
                ));
            }
            SourceSyncConflictStatus::Resolved
            | SourceSyncConflictStatus::Ignored
            | SourceSyncConflictStatus::Obsolete
                if conflict.resolution_strategy.is_none()
                    || conflict.decision_json.is_none()
                    || conflict.resolved_at.is_none() =>
            {
                return Err(format!(
                    "项目族导入包已处理源同步冲突缺少解决结果: source_sync_conflict_id={}",
                    conflict.id
                ));
            }
            _ => {}
        }
        let run = runs.get(&conflict.sync_run_id).copied().ok_or_else(|| {
            format!(
                "项目族导入包源同步冲突引用了不存在的源同步运行: source_sync_conflict_id={}, sync_run_id={}",
                conflict.id, conflict.sync_run_id
            )
        })?;
        validate_source_sync_conflict_run_context(conflict, run)?;
        if status == SourceSyncConflictStatus::Obsolete {
            // Retired comparisons are immutable history, with IDs from the recording workspace.
            continue;
        }
        validate_source_sync_conflict_json_refs(conflict, refs)?;
        validate_source_sync_conflict_target_ref(conflict, refs)?;
        if let (Some(strategy), Some(payload)) = (
            conflict.resolution_strategy.as_deref(),
            conflict.decision_json.as_ref(),
        ) {
            validate_source_sync_conflict_regenerate_scene_target(
                conflict, strategy, payload, refs,
            )?;
            if strategy == SourceSyncResolutionStrategy::RegenerateScene.as_str()
                && let Some(object) = payload.as_object()
                && let Some(action) = object.get("system_action")
            {
                ensure_package!(
                    status == SourceSyncConflictStatus::Resolved
                        && action.as_str() == Some(RESOLVED_BY_REGENERATE_SCENE_ACTION),
                    "项目族导入包 Galgame 关联冲突 system_action 无效: source_sync_conflict_id={}",
                    conflict.id
                );
                validate_json_object_keys(
                    object,
                    &["system_action", "galgame_scene_id"],
                    "Galgame 关联冲突解决记录",
                    "source_sync_conflict",
                    conflict.id,
                )?;
            } else {
                validate_source_sync_decision_payload(
                    "source_sync_conflict",
                    conflict.id,
                    strategy,
                    payload,
                    refs,
                )?;
            }
        }
    }
    Ok(())
}
