mod execution;
mod orchestration;
mod request;

pub(crate) fn prompt_output_schema(
    name: &str,
) -> Result<Option<serde_json::Value>, a4n_error::AppError> {
    let contract = if name == "scene_profile_candidates" {
        Some(request::scene_candidates_contract())
    } else {
        orchestration::output_contract(name)
    };
    contract
        .map(|contract| {
            a4n_domain::json_contract::array_output_contract_schema(&contract)
                .map_err(a4n_error::AppError::InvalidArgument)
        })
        .transpose()
}

use a4n_progress::ProgressSpan;
use a4n_prompt::rendering::PromptRenderer;
use serde_json::Value;

use super::{progress::SceneProfileSyncProgress, types::SceneProfileSyncRequestContext};
use crate::OrchestratorContext;

pub(super) use orchestration::run_scene_profile_sync_stages;
pub(super) use request::build_scene_profile_candidates_request;
#[cfg(test)]
pub(super) use request::build_scene_profile_stage_request;

pub(super) struct SceneProfileStageContext<'a, 'progress>
where
    'progress: 'a,
{
    pub(super) state: &'a OrchestratorContext,
    pub(super) prompt_renderer: &'a dyn PromptRenderer,
    pub(super) workflow_run_id: i64,
    pub(super) request_context: &'a SceneProfileSyncRequestContext,
    pub(super) progress: Option<&'a SceneProfileSyncProgress<'progress>>,
    pub(super) model_span: ProgressSpan,
    pub(super) chapter_index: usize,
    pub(super) response_chars: Vec<Value>,
}
