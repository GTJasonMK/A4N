use a4n_error::AppError;

pub(crate) fn video_llm_step_error(prompt_name: &str, err: AppError) -> AppError {
    a4n_error::llm_step_error(&format!("视频提示词步骤 {prompt_name}"), err)
}

pub(crate) fn video_db_error(error: a4n_db::video::VideoDbError) -> AppError {
    error.into()
}
