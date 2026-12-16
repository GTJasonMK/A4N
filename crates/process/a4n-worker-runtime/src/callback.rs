use a4n_error::AppError;
use a4n_worker_contract::{WorkerError, WorkerErrorCode};

pub fn callback_failure(error: AppError) -> WorkerError {
    let (code, message) = match error {
        AppError::InvalidArgument(message) => (WorkerErrorCode::InvalidRequest, message),
        AppError::Serialization(error) => (WorkerErrorCode::InvalidRequest, error.to_string()),
        AppError::Cancelled => (WorkerErrorCode::Cancelled, error.to_string()),
        AppError::Forbidden(message) => (WorkerErrorCode::Unauthorized, message),
        AppError::NotFound(message) => (WorkerErrorCode::NotFound, message),
        AppError::InvalidState { .. } => (WorkerErrorCode::Conflict, error.to_string()),
        AppError::Timeout(message) => (WorkerErrorCode::Timeout, message),
        AppError::LlmError(message) => (WorkerErrorCode::Unavailable, message),
        _ => (WorkerErrorCode::Internal, error.to_string()),
    };
    WorkerError {
        code,
        message,
        retryable: false,
    }
}

pub fn callback_app_error(error: WorkerError, operation: &str) -> AppError {
    match error.code {
        WorkerErrorCode::InvalidRequest => AppError::InvalidArgument(error.message),
        WorkerErrorCode::Cancelled => AppError::Cancelled,
        WorkerErrorCode::Unauthorized => AppError::Forbidden(error.message),
        WorkerErrorCode::NotFound => AppError::NotFound(error.message),
        WorkerErrorCode::Conflict => AppError::InvalidState {
            current: error.message,
            operation: operation.into(),
        },
        WorkerErrorCode::Timeout => AppError::Timeout(error.message),
        WorkerErrorCode::Unavailable if !error.retryable => AppError::LlmError(error.message),
        _ => AppError::ConfigError(error.message),
    }
}
