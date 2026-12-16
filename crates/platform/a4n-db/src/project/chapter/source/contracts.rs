use sea_orm::DbErr;

#[derive(Debug, thiserror::Error)]
pub enum ResolveChapterSourceError {
    #[error("{0}")]
    InvalidArgument(String),
    #[error("{0}")]
    InvalidState(String),
    #[error("{0}")]
    NotFound(String),
    #[error(transparent)]
    Database(#[from] DbErr),
}

impl From<ResolveChapterSourceError> for a4n_error::AppError {
    fn from(error: ResolveChapterSourceError) -> Self {
        match error {
            ResolveChapterSourceError::InvalidArgument(message) => Self::InvalidArgument(message),
            ResolveChapterSourceError::InvalidState(message) => Self::InvalidState {
                current: message,
                operation: "解析章节来源".into(),
            },
            ResolveChapterSourceError::NotFound(message) => Self::NotFound(message),
            ResolveChapterSourceError::Database(error) => Self::database(error),
        }
    }
}
