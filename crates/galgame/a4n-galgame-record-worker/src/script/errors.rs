use a4n_db::galgame::{
    GalgameContextRecordError, GalgameLineRecordError, GalgameLineReorderRecordError,
    GalgameProjectRecordError, GalgameSceneRecordError, GalgameScriptRecordError,
};
use a4n_error::AppError;
use a4n_galgame_core::errors::galgame_story_graph_record_error;

pub(super) fn galgame_script_record_error(err: GalgameScriptRecordError) -> AppError {
    match err {
        GalgameScriptRecordError::InvalidArgument(message) => AppError::InvalidArgument(message),
        GalgameScriptRecordError::StoryGraph(error) => galgame_story_graph_record_error(error),
        GalgameScriptRecordError::Database(error) => AppError::database(error),
    }
}

pub(super) fn galgame_project_record_error(err: GalgameProjectRecordError) -> AppError {
    match err {
        GalgameProjectRecordError::NotFound(message) => AppError::NotFound(message),
        GalgameProjectRecordError::InvalidArgument(message) => AppError::InvalidArgument(message),
        GalgameProjectRecordError::Database(err) => AppError::database(err),
    }
}

pub(super) fn galgame_context_record_error(err: GalgameContextRecordError) -> AppError {
    match err {
        GalgameContextRecordError::NotFound(message) => AppError::NotFound(message),
        GalgameContextRecordError::InvalidArgument(message) => AppError::InvalidArgument(message),
        GalgameContextRecordError::Database(err) => AppError::database(err),
    }
}

pub(super) fn galgame_line_record_error(err: GalgameLineRecordError) -> AppError {
    match err {
        GalgameLineRecordError::NotFound(message) => AppError::NotFound(message),
        GalgameLineRecordError::InvalidArgument(message) => AppError::InvalidArgument(message),
        GalgameLineRecordError::Database(err) => AppError::database(err),
    }
}

pub(super) fn galgame_line_reorder_record_error(err: GalgameLineReorderRecordError) -> AppError {
    match err {
        GalgameLineReorderRecordError::InvalidArgument(message) => {
            AppError::InvalidArgument(message)
        }
        GalgameLineReorderRecordError::Database(err) => AppError::database(err),
    }
}

pub(super) fn galgame_scene_record_error(err: GalgameSceneRecordError) -> AppError {
    match err {
        GalgameSceneRecordError::NotFound(message) => AppError::NotFound(message),
        GalgameSceneRecordError::Database(err) => AppError::database(err),
    }
}
