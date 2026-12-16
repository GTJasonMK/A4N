use a4n_db::galgame::{
    GalgameAssetPlanSpecRecordError, GalgameMediaRecordError, GalgameStoryGraphRecordError,
};
use a4n_error::AppError;

pub fn galgame_story_graph_record_error(err: GalgameStoryGraphRecordError) -> AppError {
    match err {
        GalgameStoryGraphRecordError::InvalidArgument(message) => {
            AppError::InvalidArgument(message)
        }
        GalgameStoryGraphRecordError::RevisionConflict {
            expected_revision,
            current_revision,
        } => AppError::InvalidState {
            current: format!("story_graph_revision:{current_revision}"),
            operation: format!("使用 expected_revision={expected_revision} 保存节点图"),
        },
        GalgameStoryGraphRecordError::Database(err) => AppError::database(err),
    }
}

pub fn galgame_story_runtime_record_error(
    err: a4n_db::galgame::GalgameStoryRuntimeRecordError,
) -> AppError {
    match err {
        a4n_db::galgame::GalgameStoryRuntimeRecordError::InvalidArgument(message) => {
            AppError::InvalidArgument(message)
        }
        a4n_db::galgame::GalgameStoryRuntimeRecordError::NotFound(message) => {
            AppError::NotFound(message)
        }
        a4n_db::galgame::GalgameStoryRuntimeRecordError::Conflict(message) => {
            AppError::InvalidState {
                current: message,
                operation: "更新 Galgame 运行存档".into(),
            }
        }
        a4n_db::galgame::GalgameStoryRuntimeRecordError::StoryGraph(error) => {
            galgame_story_graph_record_error(error)
        }
        a4n_db::galgame::GalgameStoryRuntimeRecordError::Database(err) => AppError::database(err),
    }
}
pub fn galgame_asset_plan_spec_record_error(err: GalgameAssetPlanSpecRecordError) -> AppError {
    match err {
        GalgameAssetPlanSpecRecordError::InvalidArgument(message) => {
            AppError::InvalidArgument(message)
        }
        GalgameAssetPlanSpecRecordError::Database(err) => AppError::database(err),
    }
}

pub fn galgame_media_record_error(err: GalgameMediaRecordError) -> AppError {
    match err {
        GalgameMediaRecordError::NotFound(message) => AppError::NotFound(message),
        GalgameMediaRecordError::InvalidArgument(message) => AppError::InvalidArgument(message),
        GalgameMediaRecordError::Database(err) => AppError::database(err),
    }
}
