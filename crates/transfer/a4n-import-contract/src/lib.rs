//! Wire contracts for the import capability.
//!
//! This crate intentionally contains no ZIP reader, parser, database, or Host
//! state so clients can use the import service without linking its renderer.

use std::collections::HashMap;

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use serde::{Deserialize, Serialize};

pub const IMPORT_SERVICE_NAME: &str = "import";
pub const IMPORT_TRANSFORM_CAPABILITY_VERSION: &str = "import-transform-v4";
pub const IMPORT_SERVICE_ADDR_ENV: &str = "A4N_IMPORT_SERVICE_ADDR";
pub const IMPORT_SERVICE_DEFAULT_ADDR: &str = "127.0.0.1:47647";
pub const MAX_PROJECT_TEXT_UPLOAD_BYTES: usize = 100 * 1024 * 1024;
pub const MAX_THEME_PACKAGE_BYTES: usize = 24 * 1024 * 1024;
pub const MAX_THEME_RESOURCE_BYTES: usize = 20 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ImportParseDocumentInput {
    pub file_type: String,
    pub bytes_base64: String,
    pub document_title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ImportParsedChapter {
    pub number: i32,
    pub title: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ImportParseDocumentOutput {
    pub chapters: Vec<ImportParsedChapter>,
}

pub fn parse_json_manifest_value<T: serde::de::DeserializeOwned>(
    manifest: serde_json::Value,
    label: impl Into<String>,
) -> Result<T, ImportContractError> {
    serde_json::from_value(manifest).map_err(|source| ImportContractError::InvalidManifestJson {
        label: label.into(),
        source,
    })
}

#[derive(Debug, thiserror::Error)]
pub enum ImportContractError {
    #[error("{label}解析失败：{source}")]
    InvalidManifestJson {
        label: String,
        #[source]
        source: serde_json::Error,
    },
    #[error("{label} base64 解码失败：{source}")]
    Base64Decode {
        label: String,
        #[source]
        source: base64::DecodeError,
    },
    #[error("{label} zip 条目重复：{path}")]
    DuplicateZipEntry { label: String, path: String },
}

fn decode_base64(label: impl Into<String>, value: &str) -> Result<Vec<u8>, ImportContractError> {
    BASE64
        .decode(value)
        .map_err(|source| ImportContractError::Base64Decode {
            label: label.into(),
            source,
        })
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ImportReadMediaPackageZipInput {
    pub zip_bytes_base64: String,
    pub manifest_path: String,
    pub package_label: String,
    pub manifest_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ImportReadThemePackageZipInput {
    pub zip_bytes_base64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ImportReadPackageZipEntryOutput {
    pub path: String,
    pub bytes_base64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ImportReadPackageZipOutput<M = serde_json::Value> {
    pub manifest: M,
    pub entries: Vec<ImportReadPackageZipEntryOutput>,
}

pub type ImportReadThemePackageZipOutput = ImportReadPackageZipOutput<String>;

impl ImportReadMediaPackageZipInput {
    pub fn from_zip_bytes(
        zip_bytes: Vec<u8>,
        manifest_path: impl Into<String>,
        package_label: impl Into<String>,
        manifest_label: impl Into<String>,
    ) -> Self {
        Self {
            zip_bytes_base64: BASE64.encode(zip_bytes),
            manifest_path: manifest_path.into(),
            package_label: package_label.into(),
            manifest_label: manifest_label.into(),
        }
    }
}

impl<M> ImportReadPackageZipOutput<M> {
    pub fn from_entries(manifest: M, entries: impl IntoIterator<Item = (String, Vec<u8>)>) -> Self {
        Self {
            manifest,
            entries: entries
                .into_iter()
                .map(|(path, bytes)| ImportReadPackageZipEntryOutput {
                    path,
                    bytes_base64: BASE64.encode(bytes),
                })
                .collect(),
        }
    }

    pub fn into_manifest_and_entries_bytes(
        self,
    ) -> Result<(M, HashMap<String, Vec<u8>>), ImportContractError> {
        let mut entries = HashMap::new();
        for entry in self.entries {
            let bytes = decode_base64(entry.path.clone(), &entry.bytes_base64)?;
            if entries.insert(entry.path.clone(), bytes).is_some() {
                return Err(ImportContractError::DuplicateZipEntry {
                    label: "导入包".to_string(),
                    path: entry.path,
                });
            }
        }
        Ok((self.manifest, entries))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_contract_rejects_unknown_fields() {
        let error = serde_json::from_value::<ImportReadMediaPackageZipInput>(serde_json::json!({
            "zip_bytes_base64": "UEsDBAo=",
            "manifest_path": "manifest.json",
            "package_label": "测试包",
            "manifest_label": "测试清单",
            "legacy_mode": true
        }))
        .expect_err("unknown import fields must fail");
        assert!(error.to_string().contains("unknown field `legacy_mode`"));
        assert!(
            serde_json::from_value::<ImportReadPackageZipOutput>(serde_json::json!({
                "manifest": {}
            }))
            .is_err()
        );
    }
}
