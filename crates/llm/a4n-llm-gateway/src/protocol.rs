use a4n_error::AppError;
use a4n_service_protocol::{
    ServiceError, ServiceErrorCode, ServiceRequest, ServiceResponse, redact_sensitive_message,
};

pub(crate) fn validate_llm_request(
    request: &ServiceRequest<
        a4n_llm_sidecar_contract::LlmGatewayPayload<a4n_llm_sidecar_contract::LlmChatRequest>,
    >,
) -> Result<(), ServiceError> {
    request.validate_known_provider_request(
        a4n_service_protocol::LLM_SERVICE_NAME,
        request.payload.provider.api_key.as_deref(),
    )?;
    let identity = &request.payload.provider.identity;
    identity
        .validate_for(a4n_llm_sidecar_contract::ModelModality::Llm)
        .and_then(|_| identity.validate_caller(request.user_id))
        .and_then(|_| {
            identity.validate_text(
                request
                    .payload
                    .request
                    .tools
                    .as_ref()
                    .is_some_and(|tools| !tools.is_empty()),
                !request.payload.request.vision_images.is_empty(),
            )
        })
        .map_err(|error| ServiceError::non_retryable(ServiceErrorCode::ConfigurationError, error))
}

pub(super) fn error_response<T>(
    request: &ServiceRequest<impl Sized>,
    error: ServiceError,
) -> ServiceResponse<T> {
    ServiceResponse::error(request.trace_context.trace_id.clone(), error)
}

fn service_error_code(err: &AppError) -> ServiceErrorCode {
    match err {
        AppError::ConfigError(_) | AppError::InvalidArgument(_) => {
            ServiceErrorCode::ConfigurationError
        }
        AppError::Cancelled => ServiceErrorCode::Cancelled,
        AppError::Timeout(_) => ServiceErrorCode::ServiceUnavailable,
        AppError::LlmError(_) => ServiceErrorCode::ProviderError,
        _ => ServiceErrorCode::Internal,
    }
}

pub(super) fn service_error(err: AppError) -> ServiceError {
    ServiceError::new(
        service_error_code(&err),
        redact_sensitive_message(err.to_string()),
        matches!(err, AppError::Timeout(_) | AppError::LlmError(_)),
    )
}
