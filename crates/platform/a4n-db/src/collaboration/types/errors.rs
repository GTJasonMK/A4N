use sea_orm::DbErr;

#[derive(Debug, thiserror::Error)]
pub enum CollaborationDbError {
    #[error("{0}")]
    InvalidArgument(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    InvalidState(String),
    #[error("{0}")]
    Internal(String),
    #[error("协作记录数据库操作失败: {0}")]
    Database(#[source] DbErr),
}

impl From<CollaborationDbError> for a4n_error::AppError {
    fn from(error: CollaborationDbError) -> Self {
        match error {
            CollaborationDbError::InvalidArgument(message) => Self::InvalidArgument(message),
            CollaborationDbError::NotFound(message) => Self::NotFound(message),
            CollaborationDbError::Forbidden(message) => Self::Forbidden(message),
            CollaborationDbError::InvalidState(current) => Self::InvalidState {
                current,
                operation: "执行项目协作操作".to_string(),
            },
            CollaborationDbError::Internal(message) => Self::Internal(anyhow::anyhow!(message)),
            CollaborationDbError::Database(error) => Self::database(error),
        }
    }
}
