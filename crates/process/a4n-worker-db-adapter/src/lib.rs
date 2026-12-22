use a4n_db::asset::AssetDbError;
use a4n_db::canvas::CanvasDbError;
use a4n_db::collaboration::CollaborationDbError;
use a4n_db::profile_material::ProfileMaterialDbError;
use a4n_db::project::{
    ProjectFamilyDbError, ProjectFamilyMetadataReadError, ProjectMutationError,
    ProjectProgressReadError,
};
use a4n_db::scene_profile::SceneProfileDbError;
use a4n_db::video::VideoDbError;
use a4n_db::workflow::{WorkflowReadError, WorkflowWriteError};
use a4n_error::AppError;
use a4n_worker_contract::WorkerFailure;

enum InternalErrorPolicy {
    Conflict,
    Internal,
}

enum InvalidDataPolicy {
    Conflict,
    InvalidRequest,
}

pub fn map_app_error(error: AppError) -> WorkerFailure {
    match error {
        AppError::InvalidArgument(message) => WorkerFailure::invalid_request(message),
        AppError::NotFound(message) => WorkerFailure::not_found(message),
        AppError::Forbidden(message) => WorkerFailure::unauthorized(message),
        AppError::Cancelled => WorkerFailure::cancelled(error.to_string()),
        AppError::InvalidState { current, operation } => {
            WorkerFailure::conflict(format!("{current}: {operation}"))
        }
        other => WorkerFailure::unavailable(other.to_string()),
    }
}

pub fn map_database_error(error: impl std::fmt::Display) -> WorkerFailure {
    WorkerFailure::unavailable(error.to_string())
}

pub fn map_asset_db_error(error: AssetDbError) -> WorkerFailure {
    match error {
        AssetDbError::InvalidArgument(message) => WorkerFailure::invalid_request(message),
        AssetDbError::NotFound(message) => WorkerFailure::not_found(message),
        AssetDbError::InvalidState { current, operation } => {
            WorkerFailure::conflict(format!("{operation}: {current}"))
        }
        AssetDbError::Database(error) => map_database_error(error),
    }
}

pub fn map_canvas_db_error(error: CanvasDbError) -> WorkerFailure {
    match error {
        CanvasDbError::InvalidArgument(message) => WorkerFailure::invalid_request(message),
        CanvasDbError::NotFound(message) => WorkerFailure::not_found(message),
        CanvasDbError::Forbidden(message) => WorkerFailure::unauthorized(message),
        CanvasDbError::VersionConflict {
            graph_id,
            expected_version,
            current_version,
        } => WorkerFailure::conflict(format!(
            "canvas_graph_version_conflict:graph_id={graph_id},expected={expected_version},current={current_version}"
        )),
        CanvasDbError::TextAssetVersionConflict {
            canvas_text_asset_id,
            expected_version,
            current_version,
        } => WorkerFailure::conflict(format!(
            "canvas_text_asset_version_conflict:asset_id={canvas_text_asset_id},expected={expected_version},current={current_version}"
        )),
        CanvasDbError::Database(error) => map_database_error(error),
    }
}

pub fn map_video_db_error(error: VideoDbError) -> WorkerFailure {
    match error {
        VideoDbError::InvalidArgument(message) => WorkerFailure::invalid_request(message),
        VideoDbError::NotFound(message) => WorkerFailure::not_found(message),
        VideoDbError::Forbidden(message) => WorkerFailure::unauthorized(message),
        VideoDbError::InvalidState { current, operation } => {
            WorkerFailure::conflict(format!("{current}: {operation}"))
        }
        VideoDbError::Database(error) => map_database_error(error),
    }
}

pub fn map_profile_material_db_error(error: ProfileMaterialDbError) -> WorkerFailure {
    match error {
        ProfileMaterialDbError::InvalidArgument(message) => WorkerFailure::invalid_request(message),
        ProfileMaterialDbError::Database { source, .. } => map_database_error(source),
    }
}

pub fn map_scene_profile_db_error(error: SceneProfileDbError) -> WorkerFailure {
    match error {
        SceneProfileDbError::InvalidArgument(message) => WorkerFailure::invalid_request(message),
        SceneProfileDbError::NotFound(message) => WorkerFailure::not_found(message),
        SceneProfileDbError::InvalidState { current, operation } => {
            WorkerFailure::conflict(format!("{operation}: {current}"))
        }
        SceneProfileDbError::Database(error) => map_database_error(error),
    }
}

pub fn map_collaboration_db_error(error: CollaborationDbError) -> WorkerFailure {
    map_collaboration_error(error, InternalErrorPolicy::Conflict)
}

pub fn map_collaboration_db_error_preserving_internal(
    error: CollaborationDbError,
) -> WorkerFailure {
    map_collaboration_error(error, InternalErrorPolicy::Internal)
}

pub fn map_project_mutation_error(error: ProjectMutationError) -> WorkerFailure {
    match error {
        ProjectMutationError::InvalidArgument(message) => WorkerFailure::invalid_request(message),
        ProjectMutationError::NotFound(message) => WorkerFailure::not_found(message),
        ProjectMutationError::Forbidden(message) => WorkerFailure::unauthorized(message),
        ProjectMutationError::Internal(message) => WorkerFailure::conflict(message),
        ProjectMutationError::Database(error) => map_database_error(error),
    }
}

pub fn map_project_family_db_error(error: ProjectFamilyDbError) -> WorkerFailure {
    match error {
        ProjectFamilyDbError::InvalidArgument(message) => WorkerFailure::invalid_request(message),
        ProjectFamilyDbError::NotFound(message) => WorkerFailure::not_found(message),
        ProjectFamilyDbError::Database(error) => map_database_error(error),
    }
}

pub fn map_project_family_metadata_read_error(
    error: ProjectFamilyMetadataReadError,
) -> WorkerFailure {
    match error {
        ProjectFamilyMetadataReadError::InvalidArgument(message) => {
            WorkerFailure::invalid_request(message)
        }
        error @ (ProjectFamilyMetadataReadError::RootProjectMissing { .. }
        | ProjectFamilyMetadataReadError::SourceSnapshotMissing { .. }) => {
            WorkerFailure::conflict(error.to_string())
        }
        ProjectFamilyMetadataReadError::Database { source, .. } => map_database_error(source),
    }
}

pub fn map_project_progress_read_error(error: ProjectProgressReadError) -> WorkerFailure {
    match error {
        ProjectProgressReadError::InvalidArgument(message) => {
            WorkerFailure::invalid_request(message)
        }
        error @ (ProjectProgressReadError::InvalidProjectKind { .. }
        | ProjectProgressReadError::InvalidProjectStatus { .. }
        | ProjectProgressReadError::InvalidProjectSource { .. }
        | ProjectProgressReadError::InvalidChapterProgress { .. }
        | ProjectProgressReadError::InvalidPersistedStatus { .. }
        | ProjectProgressReadError::InvalidPersistedReference { .. }
        | ProjectProgressReadError::SummaryMissing { .. }) => {
            WorkerFailure::conflict(error.to_string())
        }
        ProjectProgressReadError::Database { source, .. } => map_database_error(source),
    }
}

pub fn map_workflow_read_error_as_conflict(error: WorkflowReadError) -> WorkerFailure {
    map_workflow_read_error(error, InvalidDataPolicy::Conflict)
}

pub fn map_workflow_read_error_as_invalid_request(error: WorkflowReadError) -> WorkerFailure {
    map_workflow_read_error(error, InvalidDataPolicy::InvalidRequest)
}

pub fn map_workflow_write_error(error: WorkflowWriteError) -> WorkerFailure {
    match error {
        WorkflowWriteError::InvalidArgument(message) => WorkerFailure::invalid_request(message),
        WorkflowWriteError::NotFound(message) => WorkerFailure::not_found(message),
        WorkflowWriteError::InvalidData(message) => WorkerFailure::conflict(message),
        WorkflowWriteError::StatusConflict { current, operation } => {
            WorkerFailure::conflict(format!("{current}: {operation}"))
        }
        WorkflowWriteError::Database(error) => map_database_error(error),
    }
}

fn map_workflow_read_error(
    error: WorkflowReadError,
    invalid_data_policy: InvalidDataPolicy,
) -> WorkerFailure {
    match error {
        WorkflowReadError::InvalidArgument(message) => WorkerFailure::invalid_request(message),
        WorkflowReadError::NotFound(message) => WorkerFailure::not_found(message),
        WorkflowReadError::InvalidData(message) => match invalid_data_policy {
            InvalidDataPolicy::Conflict => WorkerFailure::conflict(message),
            InvalidDataPolicy::InvalidRequest => WorkerFailure::invalid_request(message),
        },
        WorkflowReadError::Database(error) => map_database_error(error),
    }
}

fn map_collaboration_error(
    error: CollaborationDbError,
    internal_error_policy: InternalErrorPolicy,
) -> WorkerFailure {
    match error {
        CollaborationDbError::InvalidArgument(message) => WorkerFailure::invalid_request(message),
        CollaborationDbError::NotFound(message) => WorkerFailure::not_found(message),
        CollaborationDbError::Forbidden(message) => WorkerFailure::unauthorized(message),
        CollaborationDbError::InvalidState(message) => WorkerFailure::conflict(message),
        CollaborationDbError::Internal(message) => match internal_error_policy {
            InternalErrorPolicy::Conflict => WorkerFailure::conflict(message),
            InternalErrorPolicy::Internal => WorkerFailure::internal(message),
        },
        CollaborationDbError::Database(error) => map_database_error(error),
    }
}

#[cfg(test)]
mod tests;
