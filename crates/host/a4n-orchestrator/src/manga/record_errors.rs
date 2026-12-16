use a4n_db::manga::MangaPromptRecordError;
use a4n_error::AppError;

pub(in crate::manga) use a4n_manga_core::pipeline::manga_stage_output_exists_error;

pub(crate) fn manga_prompt_record_error(error: MangaPromptRecordError) -> AppError {
    error.into()
}
