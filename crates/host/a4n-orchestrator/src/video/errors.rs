use a4n_error::AppError;

pub(crate) fn video_llm_step_error(prompt_name: &str, err: AppError) -> AppError {
    match err {
        AppError::Timeout(message) => {
            AppError::Timeout(format!("视频提示词步骤 {prompt_name} 超时：{message}"))
        }
        AppError::Internal(error) => internal_video_error(format!(
            "视频提示词步骤 {prompt_name} 调用 LLM 失败：{error}"
        )),
        AppError::LlmError(message) => AppError::LlmError(format!(
            "视频提示词步骤 {prompt_name} 调用 LLM 失败：{message}"
        )),
        other => other,
    }
}

fn internal_video_error(message: impl Into<String>) -> AppError {
    AppError::Internal(anyhow::anyhow!(message.into()))
}

pub(crate) fn video_db_error(error: a4n_db::video::VideoDbError) -> AppError {
    error.into()
}
