use a4n_domain::ProviderError as AppError;
use a4n_embedding_contract::EmbedTextsPayload;
use a4n_service_protocol::{
    ServiceError, ServiceErrorCode, ServiceRequest, redact_sensitive_message,
};

pub fn validate_embedding_request(
    service: &str,
    request: &ServiceRequest<EmbedTextsPayload>,
) -> Result<(), ServiceError> {
    request.validate_known_provider_request(service, request.payload.api_key.as_deref())?;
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

pub fn service_error(error: AppError) -> ServiceError {
    ServiceError::non_retryable(
        service_error_code(&error),
        redact_sensitive_message(error.to_string()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_error_redacts_secret_material() {
        let message = service_error(AppError::Configuration(
            "base_url=https://provider.example api_key=sk-test".to_string(),
        ))
        .message;
        assert!(message.contains("base_url=[REDACTED]"));
        assert!(message.contains("api_key=[REDACTED]"));
        assert!(!message.contains("provider.example"));
        assert!(!message.contains("sk-test"));
    }
}
