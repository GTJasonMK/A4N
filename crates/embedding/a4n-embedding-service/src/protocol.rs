use a4n_domain::ProviderError as AppError;
use a4n_embedding_contract::EmbedTextsPayload;
use a4n_service_protocol::{
    EMBEDDING_SERVICE_NAME, ServiceError, ServiceErrorCode, ServiceRequest,
    redact_sensitive_message,
};

pub(crate) fn validate_embedding_request(
    request: &ServiceRequest<EmbedTextsPayload>,
) -> Result<(), ServiceError> {
    request.validate_known_provider_request(
        EMBEDDING_SERVICE_NAME,
        request.payload.api_key.as_deref(),
    )?;
    request
        .payload
        .identity
        .validate_for(a4n_domain::provider_access::ModelModality::Embedding)
        .and_then(|_| request.payload.identity.validate_caller(request.user_id))
        .map_err(|error| ServiceError::non_retryable(ServiceErrorCode::ConfigurationError, error))
}

fn service_error_code(error: &AppError) -> ServiceErrorCode {
    match error {
        AppError::Configuration(_) | AppError::InvalidArgument(_) | AppError::NotFound(_) => {
            ServiceErrorCode::ConfigurationError
        }
        AppError::Cancelled => ServiceErrorCode::Cancelled,
        AppError::Embedding(_) => ServiceErrorCode::ProviderError,
        _ => ServiceErrorCode::Internal,
    }
}

pub(crate) fn service_error(error: AppError) -> ServiceError {
    ServiceError::non_retryable(
        service_error_code(&error),
        redact_sensitive_message(error.to_string()),
    )
}
