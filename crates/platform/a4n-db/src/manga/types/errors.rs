use crate::generation::GenerationDbError;
use sea_orm::DbErr;

#[derive(Debug, thiserror::Error)]
pub enum MangaPromptRecordError {
    #[error("参数错误：{0}")]
    InvalidArgument(String),
    #[error("未找到：{0}")]
    NotFound(String),
    #[error("冲突：{0}")]
    Conflict(String),
    #[error("{operation}: {source}")]
    Database {
        operation: &'static str,
        #[source]
        source: DbErr,
    },
    #[error(transparent)]
    Generation(#[from] GenerationDbError),
}

impl From<MangaPromptRecordError> for a4n_error::AppError {
    fn from(error: MangaPromptRecordError) -> Self {
        match error {
            MangaPromptRecordError::InvalidArgument(message) => Self::InvalidArgument(message),
            MangaPromptRecordError::NotFound(message) => Self::NotFound(message),
            MangaPromptRecordError::Conflict(message) => Self::InvalidState {
                current: message,
                operation: "生成漫画阶段产物".into(),
            },
            MangaPromptRecordError::Generation(GenerationDbError::InvalidArgument(message)) => {
                Self::InvalidArgument(message)
            }
            MangaPromptRecordError::Generation(GenerationDbError::NotFound(message)) => {
                Self::NotFound(message)
            }
            MangaPromptRecordError::Database { source, .. }
            | MangaPromptRecordError::Generation(GenerationDbError::Database(source)) => {
                Self::database(source)
            }
        }
    }
}

pub(in crate::manga) fn manga_record_database(
    operation: &'static str,
) -> impl FnOnce(DbErr) -> MangaPromptRecordError {
    move |source| MangaPromptRecordError::Database { operation, source }
}

#[cfg(any(feature = "manga-storage", test))]
pub(in crate::manga) fn manga_video_error(
    error: crate::video::VideoDbError,
) -> MangaPromptRecordError {
    match error {
        crate::video::VideoDbError::Database(source) => MangaPromptRecordError::Database {
            operation: "删除漫画页成图失败",
            source,
        },
        crate::video::VideoDbError::NotFound(message) => MangaPromptRecordError::NotFound(message),
        error => MangaPromptRecordError::InvalidArgument(error.to_string()),
    }
}

#[cfg(any(feature = "manga-storage", test))]
#[derive(Debug, thiserror::Error)]
pub enum MangaPipelineDbError {
    #[error(transparent)]
    Database(#[from] DbErr),
    #[error("{0}")]
    InvalidArgument(String),
    #[error(transparent)]
    Generation(#[from] GenerationDbError),
}

#[cfg(any(feature = "manga-storage", test))]
impl From<MangaPipelineDbError> for a4n_error::AppError {
    fn from(error: MangaPipelineDbError) -> Self {
        match error {
            MangaPipelineDbError::InvalidArgument(message)
            | MangaPipelineDbError::Generation(GenerationDbError::InvalidArgument(message)) => {
                Self::InvalidArgument(message)
            }
            MangaPipelineDbError::Generation(GenerationDbError::NotFound(message)) => {
                Self::NotFound(message)
            }
            MangaPipelineDbError::Database(error)
            | MangaPipelineDbError::Generation(GenerationDbError::Database(error)) => {
                Self::database(error)
            }
        }
    }
}
