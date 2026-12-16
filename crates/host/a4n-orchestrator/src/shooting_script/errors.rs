use a4n_db::{project::ResolveChapterSourceError, shooting_script::ShootingScriptDbError};
use a4n_error::AppError;

pub(crate) fn resolve_source_error(error: ResolveChapterSourceError) -> AppError {
    error.into()
}

pub(crate) fn shooting_script_db_error(error: ShootingScriptDbError) -> AppError {
    error.into()
}
