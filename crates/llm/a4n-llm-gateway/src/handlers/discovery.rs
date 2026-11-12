use a4n_error::AppError;
use a4n_model_discovery::discover_models_from_request;
use a4n_model_discovery_contract::{ModelDiscoveryRequest, ModelDiscoveryResult};
use a4n_service_protocol::{LLM_SERVICE_NAME, ServiceRequest, ServiceResponse};
use axum::Json;

use crate::protocol::{error_response, service_error};

pub(crate) async fn discover_models(
    Json(request): Json<ServiceRequest<ModelDiscoveryRequest>>,
) -> Json<ServiceResponse<ModelDiscoveryResult>> {
    if let Err(error) = request
        .validate_known_provider_request(LLM_SERVICE_NAME, request.payload.api_key.as_deref())
    {
        return Json(error_response(&request, error));
    }
    if let Err(error) = request
        .payload
        .identity
        .validate_for(a4n_domain::provider_access::ModelModality::Llm)
        .and_then(|_| request.payload.identity.validate_caller(request.user_id))
    {
        return Json(error_response(
            &request,
            a4n_service_protocol::ServiceError::non_retryable(
                a4n_service_protocol::ServiceErrorCode::ConfigurationError,
                error,
            ),
        ));
    }
    let trace_id = request.trace_context.trace_id;
    let result = discover_models_from_request(request.payload)
        .await
        .map_err(AppError::ConfigError);
    Json(ServiceResponse::from_result(
        trace_id,
        result,
        service_error,
    ))
}
