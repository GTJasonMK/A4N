//! Application error boundary shared by adapters and host-facing services.
//!
//! This crate owns error semantics without depending on the core model crate.
//! Database and host layers can convert this type at their outer boundary.

use thiserror::Error;

pub fn append_secondary_message(primary: String, secondary: Option<String>) -> String {
    match secondary.filter(|message| !message.trim().is_empty()) {
        Some(secondary) => format!("{primary}；{secondary}"),
        None => primary,
    }
}

pub fn combine_optional_errors(
    primary: Option<String>,
    secondary: Option<String>,
) -> Option<String> {
    match primary {
        Some(primary) => Some(append_secondary_message(primary, secondary)),
        None => secondary,
    }
}

/// Unified application error used at host and adapter boundaries.
#[derive(Debug, Error)]
pub enum AppError {
    #[error("内部错误：{0}")]
    Internal(anyhow::Error),

    #[cfg(feature = "database")]
    #[error("数据库错误：{0}")]
    Database(#[source] anyhow::Error),

    #[error("未找到：{0}")]
    NotFound(String),

    #[error("权限不足：{0}")]
    Forbidden(String),

    #[error("未认证：{0}")]
    Unauthorized(String),

    #[error("参数无效：{0}")]
    InvalidArgument(String),

    #[error("状态无效：当前状态 {current}，不允许操作 {operation}")]
    InvalidState { current: String, operation: String },

    #[error("LLM 调用失败：{0}")]
    LlmError(String),

    #[error("向量检索失败：{0}")]
    VectorStoreError(String),

    #[error("嵌入计算失败：{0}")]
    EmbeddingError(String),

    #[error("任务已取消")]
    Cancelled,

    #[error("任务超时：{0}")]
    Timeout(String),

    #[error("配置错误：{0}")]
    ConfigError(String),

    #[error("IO 错误：{0}")]
    Io(#[from] std::io::Error),

    #[error("序列化错误：{0}")]
    Serialization(#[from] serde_json::Error),
}

impl From<anyhow::Error> for AppError {
    fn from(error: anyhow::Error) -> Self {
        Self::Internal(error)
    }
}

pub fn llm_step_error(step: &str, error: AppError) -> AppError {
    match error {
        AppError::Timeout(message) => AppError::Timeout(format!("{step} 超时：{message}")),
        AppError::Internal(error) => {
            AppError::Internal(anyhow::anyhow!("{step} 调用 LLM 失败：{error}"))
        }
        AppError::LlmError(message) => {
            AppError::LlmError(format!("{step} 调用 LLM 失败：{message}"))
        }
        other => other,
    }
}

#[cfg(feature = "database")]
impl AppError {
    pub fn database(error: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self::Database(anyhow::Error::new(error))
    }
}

#[cfg(feature = "database")]
impl From<sea_orm::DbErr> for AppError {
    fn from(error: sea_orm::DbErr) -> Self {
        Self::database(error)
    }
}
