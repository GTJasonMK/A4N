use super::protocol::{result_response, validate_service_request};
use crate::TeraPromptEngine;
use a4n_prompt_contract::{
    CountOutput, PromptEmptyPayload, PromptEntry, PromptUpdateManyPayload, PromptUpdatePayload,
};
use a4n_service_protocol::{ServiceRequest, ServiceResponse};

pub async fn load_defaults(
    engine: &TeraPromptEngine,
    request: ServiceRequest<PromptEmptyPayload>,
) -> ServiceResponse<CountOutput> {
    if let Err(error) = validate_service_request(&request) {
        return request.error_response(error);
    }
    let result = engine
        .load_defaults()
        .await
        .map(|count| CountOutput { count });
    result_response(&request, result)
}

pub async fn update_prompt(
    engine: &TeraPromptEngine,
    request: ServiceRequest<PromptUpdatePayload>,
) -> ServiceResponse<PromptEntry> {
    if let Err(error) = validate_service_request(&request) {
        return request.error_response(error);
    }
    let payload = &request.payload;
    let result = engine
        .update_expected(
            &payload.name,
            payload.content.clone(),
            &payload.author,
            payload.expected_version.as_deref(),
        )
        .await;
    result_response(&request, result)
}

pub async fn update_many_prompts(
    engine: &TeraPromptEngine,
    request: ServiceRequest<PromptUpdateManyPayload>,
) -> ServiceResponse<Vec<PromptEntry>> {
    if let Err(error) = validate_service_request(&request) {
        return request.error_response(error);
    }
    let payload = &request.payload;
    let updates = payload
        .updates
        .iter()
        .map(|update| (update.name.clone(), update.content.clone()))
        .collect::<Vec<_>>();
    let result = engine
        .update_many(updates, &payload.author, payload.overwrite)
        .await;
    result_response(&request, result)
}
