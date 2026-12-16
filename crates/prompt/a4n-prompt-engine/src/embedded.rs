use crate::{TeraPromptEngine, service};
use a4n_prompt_client::PromptClient;
use a4n_prompt_contract::*;
use a4n_service_client::{ServiceClient, ServiceClientResult};
use a4n_service_protocol::{
    HealthStatus, PROMPT_SERVICE_NAME, ServiceHealth, ServiceRequest, ServiceResponse,
    known_service_health,
};
use async_trait::async_trait;

#[async_trait]
impl ServiceClient for TeraPromptEngine {
    async fn health(&self) -> ServiceClientResult<ServiceHealth> {
        Ok(known_service_health(
            PROMPT_SERVICE_NAME,
            env!("CARGO_PKG_VERSION"),
            HealthStatus::Healthy,
        ))
    }
}

macro_rules! embedded_prompt_methods {
    ($($method:ident($payload:ty) -> $output:ty = $handler:ident;)*) => {
        #[async_trait]
        impl PromptClient for TeraPromptEngine {
            $(async fn $method(&self, request: ServiceRequest<$payload>)
                -> ServiceClientResult<ServiceResponse<$output>>
            {
                Ok(service::$handler(self, request).await)
            })*
        }
    };
}

embedded_prompt_methods! {
    describe(PromptDescriptionsPayload) -> PromptDescriptionsOutput = describe_prompts;
    list(PromptEmptyPayload) -> PromptListOutput = list_prompts;
    get(PromptNamePayload) -> PromptEntry = get_prompt;
    render(PromptRenderPayload) -> PromptRenderOutput = render_prompt;
    render_resolved(PromptRenderResolvedPayload) -> PromptRenderOutput = render_resolved;
    validate(PromptValidatePayload) -> PromptValidateOutput = validate_prompt;
    validate_sources(PromptValidateSourcesPayload) -> CountOutput = validate_sources;
    render_ab(PromptRenderAbPayload) -> PromptRenderAbOutput = render_prompt_ab;
    load_defaults(PromptEmptyPayload) -> CountOutput = load_defaults;
    update(PromptUpdatePayload) -> PromptEntry = update_prompt;
    update_many(PromptUpdateManyPayload) -> Vec<PromptEntry> = update_many_prompts;
    version_history(PromptNamePayload) -> PromptVersionHistoryOutput = version_history;
    diff(PromptVersionDiffPayload) -> PromptVersionDiffOutput = version_diff;
    categories(PromptEmptyPayload) -> Vec<PromptCategory> = categories;
}
