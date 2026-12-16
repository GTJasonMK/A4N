use std::sync::Arc;

use a4n_prompt_contract::*;
use a4n_prompt_engine::{TeraPromptEngine, service};
use a4n_service_protocol::{
    HealthStatus, PROMPT_SERVICE_NAME, ServiceHealth, ServiceRequest, ServiceResponse,
    known_service_health,
};
use axum::{Json, extract::State};

macro_rules! prompt_routes {
    ($($name:ident($payload:ty) -> $output:ty;)*) => {
        $(pub(crate) async fn $name(
            State(engine): State<Arc<TeraPromptEngine>>,
            Json(request): Json<ServiceRequest<$payload>>,
        ) -> Json<ServiceResponse<$output>> {
            Json(service::$name(&engine, request).await)
        })*
    };
}

prompt_routes! {
    categories(PromptEmptyPayload) -> Vec<PromptCategory>;
    describe_prompts(PromptDescriptionsPayload) -> PromptDescriptionsOutput;
    get_prompt(PromptNamePayload) -> PromptEntry;
    list_prompts(PromptEmptyPayload) -> PromptListOutput;
    load_defaults(PromptEmptyPayload) -> CountOutput;
    render_prompt(PromptRenderPayload) -> PromptRenderOutput;
    render_prompt_ab(PromptRenderAbPayload) -> PromptRenderAbOutput;
    render_resolved(PromptRenderResolvedPayload) -> PromptRenderOutput;
    update_many_prompts(PromptUpdateManyPayload) -> Vec<PromptEntry>;
    update_prompt(PromptUpdatePayload) -> PromptEntry;
    validate_prompt(PromptValidatePayload) -> PromptValidateOutput;
    validate_sources(PromptValidateSourcesPayload) -> CountOutput;
    version_diff(PromptVersionDiffPayload) -> PromptVersionDiffOutput;
    version_history(PromptNamePayload) -> PromptVersionHistoryOutput;
}

pub(crate) async fn healthz() -> Json<ServiceHealth> {
    Json(known_service_health(
        PROMPT_SERVICE_NAME,
        env!("CARGO_PKG_VERSION"),
        HealthStatus::Healthy,
    ))
}
