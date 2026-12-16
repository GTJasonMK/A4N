use a4n_error::AppError;

use crate::project::ChapterMangaSourceSummary;

pub fn ensure_manga_source_can_write(
    source: &ChapterMangaSourceSummary,
    operation: &str,
) -> Result<(), AppError> {
    a4n_manga_core::validate_manga_source_write(&source.status, source.chapter_number, operation)
        .map_err(AppError::InvalidArgument)
}

#[cfg(test)]
mod tests;
