use sea_orm::DbErr;

#[derive(Debug, thiserror::Error)]
pub enum GenerationDbError {
    #[error("{0}")]
    InvalidArgument(String),
    #[error("{0}")]
    NotFound(String),
    #[error(transparent)]
    Database(#[from] DbErr),
}

impl From<GenerationDbError> for a4n_error::AppError {
    fn from(error: GenerationDbError) -> Self {
        match error {
            GenerationDbError::InvalidArgument(message) => Self::InvalidArgument(message),
            GenerationDbError::NotFound(message) => Self::NotFound(message),
            GenerationDbError::Database(error) => Self::database(error),
        }
    }
}
