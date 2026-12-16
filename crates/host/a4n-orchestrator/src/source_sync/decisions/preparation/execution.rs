use std::collections::HashSet;

use a4n_domain::source_sync::SourceSyncResolutionStrategy;
use a4n_error::AppError;
use a4n_galgame_host_contract::pipeline::GalgameSceneRegenerationRequest;

use super::{context::PreparedSourceSyncDecisionContext, plan::SourceSyncSceneHost};
use crate::OrchestratorContext;
use crate::source_sync::ApplySourceSyncApplicationInput;
use crate::source_sync::contracts::RegenerateGalgameScenePayload;
use crate::source_sync::decisions::payload::parse_decision_payload;

pub(in crate::source_sync) async fn prepare_decision_execution_context(
    service: &OrchestratorContext,
    input: &ApplySourceSyncApplicationInput<'_>,
    workflow_run_id: i64,
) -> Result<PreparedSourceSyncDecisionContext, AppError> {
    let mut scene_ids = HashSet::new();
    let requests = input
        .decisions
        .iter()
        .filter(|decision| decision.strategy == SourceSyncResolutionStrategy::RegenerateScene)
        .map(|decision| {
            let payload: RegenerateGalgameScenePayload =
                parse_decision_payload(&decision.decision_payload_json)?;
            if payload.galgame_scene_id <= 0 || !scene_ids.insert(payload.galgame_scene_id) {
                return Err(AppError::InvalidArgument(format!(
                    "局部重生成的 Galgame 场景无效或重复: {}",
                    payload.galgame_scene_id
                )));
            }
            Ok(GalgameSceneRegenerationRequest {
                project_id: input.run.derived_project_id,
                sync_run_id: input.run.id,
                workflow_run_id,
                conflict_id: decision.conflict_id,
                scene_id: payload.galgame_scene_id,
            })
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    let conflict_ids = input
        .decisions
        .iter()
        .map(|decision| decision.conflict_id)
        .collect::<Vec<_>>();
    if conflict_ids.iter().collect::<HashSet<_>>().len() != conflict_ids.len() {
        return Err(AppError::InvalidArgument("源同步决策包含重复冲突".into()));
    }
    a4n_db::source_sync::source_sync_conflicts_for_decisions(
        service.database.executor(),
        input.run.id,
        &conflict_ids,
        "prepare_source_sync_decision",
    )
    .await?;
    let mut prepared = PreparedSourceSyncDecisionContext::default();
    for request in requests {
        let host = SourceSyncSceneHost {
            service,
            run: &input.run,
            request,
            prompt_renderer: input.prompt_renderer,
        };
        let plan = input
            .galgame
            .regenerate_scene(input.user_id, request, &host)
            .await?;
        prepared
            .galgame_scene_regeneration_plans
            .insert(request.conflict_id, plan);
    }
    Ok(prepared)
}
