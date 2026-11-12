use a4n_domain::ProviderError as AppError;
use a4n_image_contract::IMAGE_SERVICE_NAME;
use a4n_image_providers::image_provider_request_body_preview;
use a4n_model_discovery::discover_models_from_request;
use a4n_model_discovery_contract::{ModelDiscoveryRequest, ModelDiscoveryResult};
use a4n_service_protocol::{ServiceRequest, ServiceResponse};
use axum::Json;
use serde_json::Value;

use crate::protocol::{result_response, service_error, validate_image_request};
use a4n_image_contract::ImageProviderPayload;

pub(crate) async fn request_preview(
    Json(request): Json<ServiceRequest<ImageProviderPayload>>,
) -> Json<ServiceResponse<Value>> {
    if let Err(error) = validate_image_request(&request) {
        return Json(request.error_response(error));
    }
    Json(result_response(
        &request,
        image_provider_request_body_preview(
            request.payload.identity.adapter.backend_id(),
            &request.payload.request,
        ),
    ))
}

pub(crate) async fn discover_models(
    Json(request): Json<ServiceRequest<ModelDiscoveryRequest>>,
) -> Json<ServiceResponse<ModelDiscoveryResult>> {
    if let Err(error) = request
        .validate_known_provider_request(IMAGE_SERVICE_NAME, request.payload.api_key.as_deref())
    {
        return Json(request.error_response(error));
    }
    if let Err(error) = request
        .payload
        .identity
        .validate_for(a4n_domain::provider_access::ModelModality::Image)
        .and_then(|_| request.payload.identity.validate_caller(request.user_id))
    {
        return Json(
            request.error_response(a4n_service_protocol::ServiceError::non_retryable(
                a4n_service_protocol::ServiceErrorCode::ConfigurationError,
                error,
            )),
        );
    }
    let trace_id = request.trace_context.trace_id;
    let result = discover_models_from_request(request.payload)
        .await
        .map_err(AppError::Configuration);
    Json(ServiceResponse::from_result(
        trace_id,
        result,
        service_error,
    ))
}
