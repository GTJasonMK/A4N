use a4n_error::AppError;

impl From<crate::ProviderError> for AppError {
    fn from(error: crate::ProviderError) -> Self {
        match error {
            crate::ProviderError::InvalidArgument(message) => Self::InvalidArgument(message),
            crate::ProviderError::Configuration(message) => Self::ConfigError(message),
            crate::ProviderError::Provider(message) | crate::ProviderError::Internal(message) => {
                Self::Internal(anyhow::anyhow!(message))
            }
            crate::ProviderError::Embedding(message) => Self::EmbeddingError(message),
            crate::ProviderError::VectorStore(message) => Self::VectorStoreError(message),
            crate::ProviderError::Timeout(message) => Self::Timeout(message),
            crate::ProviderError::Cancelled => Self::Cancelled,
            crate::ProviderError::NotFound(message) => Self::NotFound(message),
        }
    }
}

impl From<crate::auth::UserRoleParseError> for AppError {
    fn from(error: crate::auth::UserRoleParseError) -> Self {
        Self::InvalidArgument(error.to_string())
    }
}

impl From<crate::profile_text::ProfileTextError> for AppError {
    fn from(error: crate::profile_text::ProfileTextError) -> Self {
        Self::InvalidArgument(error.to_string())
    }
}

impl From<crate::project::ProjectStatusParseError> for AppError {
    fn from(error: crate::project::ProjectStatusParseError) -> Self {
        Self::InvalidArgument(error.to_string())
    }
}

impl From<crate::prompt_language::PromptLanguageError> for AppError {
    fn from(error: crate::prompt_language::PromptLanguageError) -> Self {
        Self::InvalidArgument(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProviderError;

    #[test]
    fn provider_errors_keep_their_application_error_semantics() {
        for (error, expected) in [
            (
                ProviderError::InvalidArgument("input".into()),
                "参数无效：input",
            ),
            (
                ProviderError::Configuration("config".into()),
                "配置错误：config",
            ),
            (
                ProviderError::Provider("provider".into()),
                "内部错误：provider",
            ),
            (
                ProviderError::Internal("internal".into()),
                "内部错误：internal",
            ),
            (
                ProviderError::Embedding("embedding".into()),
                "嵌入计算失败：embedding",
            ),
            (
                ProviderError::VectorStore("vector".into()),
                "向量检索失败：vector",
            ),
            (
                ProviderError::Timeout("timeout".into()),
                "任务超时：timeout",
            ),
            (ProviderError::Cancelled, "任务已取消"),
            (ProviderError::NotFound("missing".into()), "未找到：missing"),
        ] {
            assert_eq!(AppError::from(error).to_string(), expected);
        }
    }

    #[test]
    fn domain_validation_errors_remain_invalid_arguments() {
        let errors = [
            AppError::from(crate::auth::UserRoleParseError("owner".into())),
            AppError::from(crate::profile_text::ProfileTextError::Empty {
                field: "name".into(),
            }),
            AppError::from(crate::project::ProjectStatusParseError("unknown".into())),
            AppError::from(crate::prompt_language::PromptLanguageError::Missing),
        ];
        for error in errors {
            assert!(matches!(error, AppError::InvalidArgument(_)));
        }
    }
}
