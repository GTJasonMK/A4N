use a4n_db::manga::MangaPromptRecordError;
use a4n_error::AppError;

pub(crate) fn manga_prompt_record_error(error: MangaPromptRecordError) -> AppError {
    error.into()
}
