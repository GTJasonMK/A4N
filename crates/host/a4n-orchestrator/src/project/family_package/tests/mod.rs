//! 项目族包纯校验单测（无 Host/DB）。

use super::validation::{validate_media_bytes, validate_media_manifest};
use super::*;
use crate::media::{
    MEDIA_BINDING_ROLES, MEDIA_BINDING_TARGET_KINDS, MEDIA_KIND_AUDIO, MEDIA_KIND_VIDEO,
    MEDIA_ORIGIN_ASSEMBLED_PREVIEW, MEDIA_ORIGIN_EXTRACTED_FRAME, MEDIA_ORIGIN_IMPORTED,
    MEDIA_STATUS_CANCELLED, MEDIA_STATUS_FAILED, MEDIA_STATUS_RUNNING,
};
use crate::project::{PROJECT_KIND_TEXT, PROJECT_KIND_VIDEO, SOURCE_SYNC_CURRENT};
use a4n_db::generation::{
    GENERATION_ENTITY_ROLES, GENERATION_MEDIA_REF_ROLES, GENERATION_PROMPT_KINDS,
    GENERATION_SPEC_STATUSES, GENERATION_SPEC_TARGET_ENTITY_KINDS, GENERATION_SPEC_TARGET_KINDS,
    GENERATION_TEXT_ANCHOR_ROLES,
};
use a4n_domain::media::{MEDIA_KIND_IMAGE, MEDIA_ORIGIN_GENERATED};
use a4n_domain::source_sync::{
    SourceSyncChangeKind, SourceSyncConflictSeverity, SourceSyncConflictStatus,
    SourceSyncDecisionActor, SourceSyncLocalStateKind, SourceSyncResolutionStrategy,
    SourceSyncRunMode, SourceSyncRunStatus,
};
use a4n_import_review_core::validate_family_package_manifest as validate_package_manifest;
use chrono::NaiveDate;

mod fixtures {
    mod galgame;
    mod media_generation;
    mod project;
    mod source_snapshot;
    mod source_sync;
    mod story;

    pub(super) use galgame::*;
    pub(super) use media_generation::*;
    pub(super) use project::*;
    pub(super) use source_snapshot::*;
    pub(super) use source_sync::*;
    pub(super) use story::*;
}

use fixtures::*;

fn dt() -> chrono::NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 1, 2)
        .unwrap()
        .and_hms_opt(3, 4, 5)
        .unwrap()
}

const PROJECT_KIND_GALGAME_TEST: &str = "galgame";
const SOURCE_SYNC_ROOT_UPDATED: &str = "root_updated";
const SOURCE_SYNC_CONFLICT: &str = "conflict";
const SOURCE_SYNC_DETACHED: &str = "detached";

#[test]
fn validate_package_manifest_accepts_unified_project_bundle_family_modes() {
    for mode in ["project_bundle_family", "project_bundle_derived"] {
        let mut package = package_with_derived_project();
        package.mode = mode.to_string();
        validate_package_manifest(&package)
            .unwrap_or_else(|error| panic!("统一项目包嵌套项目族模式 {mode} 应通过校验: {error}"));
    }
}

#[test]
fn validate_package_manifest_rejects_blank_project_title() {
    let mut package = package_with_derived_project();
    package.projects[0].title = " ".to_string();

    let error = validate_package_manifest(&package).expect_err("空项目标题必须失败");
    assert!(error.contains("项目标题"));
}

mod core_validation;
mod media_validation;
mod source_sync_validation;
mod video_validation;
