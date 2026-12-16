use std::{collections::HashMap, io::Cursor};

use a4n_import_contract::{
    ImportReadThemePackageZipInput, ImportReadThemePackageZipOutput, MAX_THEME_PACKAGE_BYTES,
    MAX_THEME_RESOURCE_BYTES,
};
use serde_json::Value;
use zip::ZipArchive;

use crate::{
    archive::{decode_base64, read_zip_entry_bytes},
    errors::ImportTransformError,
    json::parse_json_manifest,
};

const THEME_PACKAGE: &str = "主题包";

pub fn read_theme_package_zip(
    input: ImportReadThemePackageZipInput,
) -> Result<ImportReadThemePackageZipOutput, ImportTransformError> {
    let bytes = decode_base64(THEME_PACKAGE, input.zip_bytes_base64.trim())?;
    if bytes.is_empty() || bytes.len() > MAX_THEME_PACKAGE_BYTES {
        return Err(ImportTransformError::InvalidDocument(
            "主题包大小超出限制".into(),
        ));
    }
    let mut zip =
        ZipArchive::new(Cursor::new(bytes)).map_err(|source| ImportTransformError::OpenZip {
            label: THEME_PACKAGE.into(),
            source,
        })?;
    let mut declared_bytes = 0_u64;
    for index in 0..zip.len() {
        let entry =
            zip.by_index(index)
                .map_err(|source| ImportTransformError::ReadZipEntryByIndex {
                    label: THEME_PACKAGE.into(),
                    index,
                    source,
                })?;
        declared_bytes = declared_bytes.saturating_add(entry.size());
        if declared_bytes > MAX_THEME_PACKAGE_BYTES as u64 {
            return Err(ImportTransformError::InvalidDocument(
                "主题包解压后大小超出限制".into(),
            ));
        }
    }

    let mut remaining = MAX_THEME_PACKAGE_BYTES as u64;
    let manifest_bytes = read_zip_entry_bytes(&mut zip, "theme.json", THEME_PACKAGE, remaining)?;
    remaining -= manifest_bytes.len() as u64;
    let manifest_text = String::from_utf8(manifest_bytes).map_err(|error| {
        ImportTransformError::InvalidDocument(format!("主题清单不是 UTF-8：{error}"))
    })?;
    let manifest: Value = parse_json_manifest(manifest_text.as_bytes(), "主题清单")?;
    let resources = manifest
        .get("resources")
        .and_then(Value::as_array)
        .ok_or_else(|| ImportTransformError::InvalidManifestShape {
            label: "主题清单".into(),
            message: "resources 必须是数组".into(),
        })?;
    let mut entries = HashMap::new();
    for resource in resources {
        let path = resource
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| ImportTransformError::InvalidManifestShape {
                label: "主题清单".into(),
                message: "主题资源路径必须是字符串".into(),
            })?;
        if entries.contains_key(path) {
            return Err(ImportTransformError::DuplicateDeclaredZipEntry {
                label: THEME_PACKAGE.into(),
                path: path.into(),
            });
        }
        let bytes = read_zip_entry_bytes(
            &mut zip,
            path,
            THEME_PACKAGE,
            remaining.min(MAX_THEME_RESOURCE_BYTES as u64),
        )?;
        if bytes.is_empty() {
            return Err(ImportTransformError::InvalidDocument(
                "主题包资源大小无效".into(),
            ));
        }
        remaining -= bytes.len() as u64;
        entries.insert(path.to_string(), bytes);
    }
    Ok(ImportReadThemePackageZipOutput::from_entries(
        manifest_text,
        entries,
    ))
}
