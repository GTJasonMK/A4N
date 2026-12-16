//! Pure import transformation contracts.
//!
//! This crate intentionally does not know about projects, permissions, IDs,
//! repositories, or the application database. Host/orchestrator code owns those
//! business concerns.

mod archive;
mod document;
mod errors;
pub mod file_parsers;
mod json;
mod media_package;
mod theme_package;

pub use a4n_import_contract::parse_json_manifest_value;
pub use a4n_import_contract::{ImportReadMediaPackageZipInput, ImportReadPackageZipOutput};
pub use document::{parse_document, parse_import_file_bytes};
pub use errors::ImportTransformError;
pub use media_package::{
    read_media_package_zip, read_media_package_zip_bytes, read_media_package_zip_reader,
};
pub use theme_package::read_theme_package_zip;

#[cfg(test)]
mod tests;
