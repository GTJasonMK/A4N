#[derive(Debug, thiserror::Error)]
pub enum WorkflowReadError {
    #[error("{0}")]
    InvalidArgument(String),
    #[error("{0}")]
    NotFound(String),
    #[error("持久化工作流数据无效: {0}")]
    InvalidData(String),
    #[error("工作流读取数据库操作失败: {0}")]
    Database(#[source] sea_orm::DbErr),
}

impl From<WorkflowReadError> for a4n_error::AppError {
    fn from(error: WorkflowReadError) -> Self {
        match error {
            WorkflowReadError::InvalidArgument(message) => Self::InvalidArgument(message),
            WorkflowReadError::NotFound(message) => Self::NotFound(message),
            WorkflowReadError::InvalidData(message) => Self::Internal(anyhow::anyhow!(message)),
            WorkflowReadError::Database(error) => Self::database(error),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum WorkflowWriteError {
    #[error("{0}")]
    InvalidArgument(String),
    #[error("{0}")]
    NotFound(String),
    #[error("持久化工作流数据无效: {0}")]
    InvalidData(String),
    #[error("当前状态 {current} 不允许执行 {operation}")]
    StatusConflict { current: String, operation: String },
    #[error("工作流写入数据库操作失败: {0}")]
    Database(#[source] sea_orm::DbErr),
}

impl From<WorkflowWriteError> for a4n_error::AppError {
    fn from(error: WorkflowWriteError) -> Self {
        match error {
            WorkflowWriteError::InvalidArgument(message) => Self::InvalidArgument(message),
            WorkflowWriteError::NotFound(message) => Self::NotFound(message),
            WorkflowWriteError::InvalidData(message) => Self::Internal(anyhow::anyhow!(message)),
            WorkflowWriteError::StatusConflict { current, .. }
                if current == a4n_domain::workflow::WORKFLOW_STATUS_CANCELLED =>
            {
                Self::Cancelled
            }
            WorkflowWriteError::StatusConflict { current, operation } => {
                Self::InvalidState { current, operation }
            }
            WorkflowWriteError::Database(error) => Self::database(error),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum WorkflowCheckpointContractError {
    #[error("{0}")]
    Invalid(String),
    #[error("工作流断点 JSON 序列化失败: {0}")]
    Serialization(#[source] serde_json::Error),
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub(in crate::workflow) struct WorkflowValidationError(pub(in crate::workflow) String);

impl From<WorkflowValidationError> for WorkflowReadError {
    fn from(error: WorkflowValidationError) -> Self {
        Self::InvalidArgument(error.to_string())
    }
}

impl From<WorkflowValidationError> for WorkflowWriteError {
    fn from(error: WorkflowValidationError) -> Self {
        Self::InvalidArgument(error.to_string())
    }
}

impl From<WorkflowValidationError> for WorkflowCheckpointContractError {
    fn from(error: WorkflowValidationError) -> Self {
        Self::Invalid(error.to_string())
    }
}

impl From<WorkflowReadError> for WorkflowWriteError {
    fn from(error: WorkflowReadError) -> Self {
        match error {
            WorkflowReadError::InvalidArgument(message) => Self::InvalidArgument(message),
            WorkflowReadError::NotFound(message) => Self::NotFound(message),
            WorkflowReadError::InvalidData(message) => Self::InvalidData(message),
            WorkflowReadError::Database(source) => Self::Database(source),
        }
    }
}

impl From<crate::generation::GenerationLifecycleGateError> for WorkflowWriteError {
    fn from(error: crate::generation::GenerationLifecycleGateError) -> Self {
        use crate::generation::GenerationLifecycleGateError as GateError;
        match error {
            GateError::InvalidArgument(message) => Self::InvalidArgument(message),
            GateError::NotFound(message) => Self::NotFound(message),
            GateError::Blocked(message) => Self::StatusConflict {
                current: "project_lifecycle_gate".to_string(),
                operation: message,
            },
            GateError::Corrupt(message) => Self::InvalidData(message),
            GateError::Database(error) => Self::Database(error),
        }
    }
}
