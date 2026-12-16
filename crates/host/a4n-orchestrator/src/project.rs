pub(crate) use a4n_db::project::family::import::ProjectFamilyImportPackage;
pub(crate) use a4n_db::project::{
    ChapterMangaSourceSummary, ForeshadowingAnalysisDraft, ProjectFamilyExportRows,
    ProjectFamilyExportSelection, normalize_project_type,
};
pub(crate) use a4n_db::project::{PROJECT_KIND_CANVAS, PROJECT_KIND_TEXT};
#[cfg(test)]
pub(crate) use a4n_db::project::{PROJECT_KIND_VIDEO, SOURCE_SYNC_CURRENT};
pub(crate) use a4n_db::project::{
    ProjectFamilyContext, ProjectFamilyMetadata, ProjectFamilyMetadataQuery, ProjectProgressQuery,
};
pub(crate) use a4n_domain::project::{ProjectProgressSummary, ProjectSourceMode};
use a4n_domain::project_reset::{
    FreeformVideoGeneratedDataResetResult, ProjectGeneratedDataResetOutcome,
};

/// application 层项目生成数据重置结果：按项目类型分支，供 Host 做文件/RAG 副作用。
pub enum ProjectGeneratedDataResetApplicationResult {
    /// 文本/派生等标准重置。
    Standard(ProjectGeneratedDataResetOutcome),
    /// 自由画布视频重置。
    Freeform {
        result: FreeformVideoGeneratedDataResetResult,
    },
}

/// 项目 ID 必须为正。
pub(crate) fn ensure_positive_project_id(project_id: i64) -> Result<(), a4n_error::AppError> {
    if project_id <= 0 {
        return Err(a4n_error::AppError::InvalidArgument(
            "项目 ID 必须大于 0".to_string(),
        ));
    }
    Ok(())
}

mod chapters;
mod duplication {
    #[cfg(test)]
    mod tests;
}
mod bundle;
mod errors;
mod family_package;
mod family_transfer;
mod package_transfer;
mod video_studio_package;
mod video_studio_transfer;

pub(crate) use a4n_api_contract::project_transfer::package_rules::{
    collect_unique_ids, media_asset_path, required_package_extension, required_path_extension,
    sha256_bytes, validate_canvas_project,
};
#[cfg(test)]
pub(crate) use a4n_api_contract::project_transfer::package_rules::{hash_json, hash_text};
pub(crate) use a4n_api_contract::project_transfer::{
    CanvasProjectTransferApplicationPort, ExportCanvasProjectApplicationInput,
    ExportDerivedProjectPackageApplicationInput, ExportProjectFamilyPackageApplicationInput,
    ExportedProjectPackage, ImportProjectPackageApplicationInput, MediaFileEntry,
    ProjectFamilyTransferApplicationPort, ProjectPackageTransferError,
    ProjectPackageTransferHostPort,
};
#[cfg(test)]
pub(crate) use a4n_import_review_core::validate_family_package_manifest;
#[cfg(test)]
pub(crate) use family_package::PROJECT_FAMILY_PACKAGE_VERSION;
pub(crate) use family_package::{
    MANIFEST_PATH as FAMILY_PACKAGE_MANIFEST_PATH, ProjectFamilyPackage,
};
pub(crate) use family_package::{
    assemble_project_family_export_package, family_media_package_path,
    family_package_from_manifest, into_family_import_package,
    validate_media_manifest as validate_family_media_manifest,
};
pub(crate) use family_transfer::{
    imported_project_family_media_path, project_family_export_media_files,
};
pub(crate) use package_transfer::{
    ImportMediaPayload, ProjectPackageMediaWriter, import_result_with_file_rollback,
    index_import_media_payload, media_file_key, project_package_export_input,
};

pub(crate) use bundle::{
    MANIFEST_PATH as PROJECT_BUNDLE_MANIFEST_PATH, ProjectBundlePackage, ProjectBundleProviderSlot,
    add_canvas_provider_slot, assemble_project_bundle, validate_provider_slots,
};

pub(crate) use video_studio_package::{MANIFEST_PATH, VideoStudioProjectPackage};
#[cfg(test)]
pub(crate) use video_studio_package::{PACKAGE_MODE, VIDEO_STUDIO_PACKAGE_VERSION};
pub(crate) use video_studio_package::{
    assemble_video_studio_export_package,
    validate_package_manifest as validate_canvas_package_manifest,
};
pub(crate) use video_studio_transfer::video_studio_export_media_files;

pub(crate) use chapters::validate_chapter_generation_number;
pub(crate) use errors::blueprint_restore_error_to_app;
pub(crate) use errors::foreshadowing_db_error_to_app_error;
pub(crate) use errors::project_basic_record_error_to_app_error;
pub(crate) use errors::project_chapter_context_error_to_app_error;
pub(crate) use errors::project_chapter_scene_record_error_to_app_error;
pub(crate) use errors::project_chapter_scene_write_error_to_app_error;
pub(crate) use errors::project_duplicate_error_to_app_error;
pub(crate) use errors::project_family_error_to_app_error;
pub(crate) use errors::project_family_export_error_to_app_error;
pub(crate) use errors::project_family_import_error_to_app_error;
pub(crate) use errors::project_family_metadata_read_error_to_app_error;
pub(crate) use errors::project_mutation_error_to_app_error;
pub(crate) use errors::project_outline_record_error_to_app_error;
pub(crate) use errors::project_progress_read_error_to_app_error;
pub(crate) use errors::project_reset_error_to_app_error;
pub(crate) use errors::project_status_read_error_to_app_error;
pub(crate) use errors::project_status_write_error_to_app_error;
