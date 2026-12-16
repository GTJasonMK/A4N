use super::protocol::{result_response, validate_service_request};
use crate::TeraPromptEngine;
use a4n_prompt_contract::{
    CountOutput, PromptCategory, PromptDescriptionsOutput, PromptDescriptionsPayload,
    PromptEmptyPayload, PromptEntry, PromptListOutput, PromptNamePayload, PromptRenderAbOutput,
    PromptRenderAbPayload, PromptRenderOutput, PromptRenderPayload, PromptRenderResolvedPayload,
    PromptValidateOutput, PromptValidatePayload, PromptValidateSourcesPayload,
    PromptVersionDiffOutput, PromptVersionDiffPayload, PromptVersionHistoryOutput,
};
use a4n_service_protocol::{ServiceRequest, ServiceResponse};
use std::collections::HashSet;

pub async fn describe_prompts(
    engine: &TeraPromptEngine,
    request: ServiceRequest<PromptDescriptionsPayload>,
) -> ServiceResponse<PromptDescriptionsOutput> {
    if let Err(error) = validate_service_request(&request) {
        return request.error_response(error);
    }
    result_response(
        &request,
        engine.describe(&request.payload.names, request.payload.resolve_imports),
    )
}

pub async fn list_prompts(
    engine: &TeraPromptEngine,
    request: ServiceRequest<PromptEmptyPayload>,
) -> ServiceResponse<PromptListOutput> {
    if let Err(error) = validate_service_request(&request) {
        return request.error_response(error);
    }
    let prompts = engine.list_all();
    request.ok_response(PromptListOutput { prompts })
}

pub async fn get_prompt(
    engine: &TeraPromptEngine,
    request: ServiceRequest<PromptNamePayload>,
) -> ServiceResponse<PromptEntry> {
    if let Err(error) = validate_service_request(&request) {
        return request.error_response(error);
    }
    result_response(&request, engine.get(&request.payload.name))
}

pub async fn render_prompt(
    engine: &TeraPromptEngine,
    request: ServiceRequest<PromptRenderPayload>,
) -> ServiceResponse<PromptRenderOutput> {
    if let Err(error) = validate_service_request(&request) {
        return request.error_response(error);
    }
    let payload = &request.payload;
    let result = if payload.resolve_only {
        engine.resolve_definition_value(
            &payload.template_name,
            payload.definition_override.as_ref(),
            request.project_id,
        )
    } else if let Some(definition) = &payload.definition_override {
        engine.render_definition_value(
            &payload.template_name,
            definition,
            &payload.variables,
            request.project_id,
        )
    } else {
        engine.render_request_definition(
            &payload.template_name,
            &payload.variables,
            request.project_id,
        )
    }
    .map(|definition| PromptRenderOutput { definition });
    result_response(&request, result)
}

pub async fn validate_prompt(
    engine: &TeraPromptEngine,
    request: ServiceRequest<PromptValidatePayload>,
) -> ServiceResponse<PromptValidateOutput> {
    if let Err(error) = validate_service_request(&request) {
        return request.error_response(error);
    }
    let variables: HashSet<String> = request.payload.variables.iter().cloned().collect();
    let result = engine
        .validate_variables(&request.payload.template_name, &variables)
        .map(|missing| PromptValidateOutput { missing });
    result_response(&request, result)
}

pub async fn render_resolved(
    _: &TeraPromptEngine,
    request: ServiceRequest<PromptRenderResolvedPayload>,
) -> ServiceResponse<PromptRenderOutput> {
    if let Err(error) = validate_service_request(&request) {
        return request.error_response(error);
    }
    let payload = &request.payload;
    let result = if payload.definition.imports.is_empty() {
        crate::render_definition(&payload.definition, &payload.variables)
    } else {
        Err("渲染快照仍含未解析的共享组件".into())
    };
    result_response(
        &request,
        result
            .map(|definition| PromptRenderOutput { definition })
            .map_err(a4n_error::AppError::InvalidArgument),
    )
}

pub async fn validate_sources(
    _: &TeraPromptEngine,
    request: ServiceRequest<PromptValidateSourcesPayload>,
) -> ServiceResponse<CountOutput> {
    if let Err(error) = validate_service_request(&request) {
        return request.error_response(error);
    }
    result_response(
        &request,
        crate::validate_source_templates(&request.payload.sources).map(|()| CountOutput {
            count: request.payload.sources.len(),
        }),
    )
}

pub async fn render_prompt_ab(
    engine: &TeraPromptEngine,
    request: ServiceRequest<PromptRenderAbPayload>,
) -> ServiceResponse<PromptRenderAbOutput> {
    if let Err(error) = validate_service_request(&request) {
        return request.error_response(error);
    }
    let payload = &request.payload;
    let result = engine
        .render_ab(
            &payload.template_name,
            &payload.variables,
            request.project_id,
        )
        .map(|(current, original)| PromptRenderAbOutput { current, original });
    result_response(&request, result)
}

pub async fn version_history(
    engine: &TeraPromptEngine,
    request: ServiceRequest<PromptNamePayload>,
) -> ServiceResponse<PromptVersionHistoryOutput> {
    if let Err(error) = validate_service_request(&request) {
        return request.error_response(error);
    }
    let result = engine
        .version_history(&request.payload.name)
        .map(|versions| PromptVersionHistoryOutput {
            versions: versions.into_iter().map(Into::into).collect(),
        });
    result_response(&request, result)
}

pub async fn version_diff(
    engine: &TeraPromptEngine,
    request: ServiceRequest<PromptVersionDiffPayload>,
) -> ServiceResponse<PromptVersionDiffOutput> {
    if let Err(error) = validate_service_request(&request) {
        return request.error_response(error);
    }
    let payload = &request.payload;
    let result = engine
        .diff(&payload.name, &payload.version_a, &payload.version_b)
        .map(|diff| PromptVersionDiffOutput { diff });
    result_response(&request, result)
}

pub async fn categories(
    engine: &TeraPromptEngine,
    request: ServiceRequest<PromptEmptyPayload>,
) -> ServiceResponse<Vec<PromptCategory>> {
    if let Err(error) = validate_service_request(&request) {
        return request.error_response(error);
    }
    result_response(&request, engine.categories())
}
