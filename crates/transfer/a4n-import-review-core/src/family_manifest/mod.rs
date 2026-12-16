//! Strict validation of normalized project family manifests.

use std::collections::{BTreeSet, HashMap, HashSet};

use a4n_api_contract::project_transfer::json_field_rules::{
    required_json_i32_field, required_json_i64_field, required_json_string_field,
    required_optional_json_string_field,
};
use a4n_api_contract::project_transfer::package_rules::{
    hash_json, hash_text, is_valid_snapshot_outline_kind, is_valid_snapshot_profile_kind,
    parse_chapter_scope_json, sha256_bytes, validate_import_unique_ids,
    validate_import_unique_key_strings, validate_snapshot_payload_identity,
};
use a4n_api_contract::project_transfer::{PROJECT_FAMILY_PACKAGE_VERSION, ProjectFamilyPackage};
use a4n_db::project::{
    PROJECT_KIND_TEXT, PROJECT_KIND_VIDEO, SOURCE_SYNC_CURRENT, is_valid_source_sync_status,
    normalize_derived_project_kind, normalize_project_kind, normalize_project_type,
    snapshot_profile_key,
};

macro_rules! ensure_package {
    ($condition:expr, $($arg:tt)*) => {
        if !$condition {
            return Err(format!($($arg)*));
        }
    };
}

mod anchors;
mod authoring;
mod galgame;
mod generation;
mod generation_params_rules;
mod manga;
mod package;
mod source_snapshots;
mod source_sync;
mod text_core;
mod video;
mod visual_plan;

use generation_params_rules::*;
pub use package::validate_package_manifest;
