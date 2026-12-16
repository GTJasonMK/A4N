use std::collections::{HashMap, HashSet};

use crate::project::{imported_project_family_media_path, required_package_extension};
use a4n_api_contract::project_transfer::{
    MediaFileEntry, ProjectPackageExportInput, ProjectPackageTransferError,
    ProjectPackageTransferHostPort,
};
use a4n_db::canvas::{VideoStudioProjectImportMediaError, VideoStudioProjectImportMediaFileWriter};
use a4n_db::project::family::import::{
    ProjectFamilyMediaFileImporter, ProjectFamilyMediaImportError,
};
use a4n_error::AppError;
use serde::Serialize;

#[derive(Debug)]
pub(crate) struct ImportMediaPayload {
    pub entries: HashMap<(String, i64, String), MediaFileEntry>,
    pub bytes: HashMap<String, Vec<u8>>,
}

pub(crate) fn media_file_key(
    owner_kind: &str,
    owner_id: i64,
    field: &str,
) -> (String, i64, String) {
    (owner_kind.to_string(), owner_id, field.to_string())
}

pub(crate) fn project_package_export_input<T: Serialize>(
    package: &T,
    media_files: &[MediaFileEntry],
    manifest_path: &str,
    manifest_label: &str,
    package_label: &str,
) -> Result<ProjectPackageExportInput, ProjectPackageTransferError> {
    Ok(ProjectPackageExportInput {
        manifest: serde_json::to_value(package)
            .map_err(|error| ProjectPackageTransferError::Message(error.to_string()))?,
        manifest_path: manifest_path.to_string(),
        manifest_label: manifest_label.to_string(),
        package_label: package_label.to_string(),
        media_files: media_files.to_vec(),
    })
}

pub(crate) fn index_import_media_payload(
    media_files: &[MediaFileEntry],
    bytes: HashMap<String, Vec<u8>>,
) -> Result<ImportMediaPayload, String> {
    let mut entries = HashMap::with_capacity(media_files.len());
    let mut package_paths = HashSet::with_capacity(media_files.len());
    for entry in media_files {
        let key = media_file_key(&entry.owner_kind, entry.owner_id, &entry.field);
        if entries.insert(key, entry.clone()).is_some() {
            return Err(format!(
                "媒体文件清单重复: owner_kind={}, owner_id={}, field={}",
                entry.owner_kind, entry.owner_id, entry.field
            ));
        }
        if !package_paths.insert(entry.package_path.clone()) {
            return Err(format!(
                "媒体文件清单 package_path 重复: {}",
                entry.package_path
            ));
        }
        let Some(file_bytes) = bytes.get(&entry.package_path) else {
            return Err(format!("项目包缺少媒体文件 {}", entry.package_path));
        };
        if file_bytes.is_empty() {
            return Err(format!("项目包媒体文件内容为空: {}", entry.package_path));
        }
    }
    if bytes.len() != package_paths.len() || bytes.keys().any(|path| !package_paths.contains(path))
    {
        return Err("媒体文件 payload 包含清单外字节".to_string());
    }
    Ok(ImportMediaPayload { entries, bytes })
}

impl ImportMediaPayload {
    fn file(
        &self,
        owner_kind: &str,
        owner_id: i64,
        field: &str,
    ) -> Result<Option<(&str, &[u8])>, String> {
        let Some(entry) = self
            .entries
            .get(&media_file_key(owner_kind, owner_id, field))
        else {
            return Ok(None);
        };
        let bytes = self
            .bytes
            .get(&entry.package_path)
            .ok_or_else(|| format!("媒体文件字节缺失: {}", entry.package_path))?;
        Ok(Some((&entry.package_path, bytes)))
    }
}

pub(crate) struct ProjectPackageMediaWriter<'a> {
    host_port: &'a mut dyn ProjectPackageTransferHostPort,
    media_payload: &'a ImportMediaPayload,
    label: &'static str,
}

impl<'a> ProjectPackageMediaWriter<'a> {
    pub(crate) fn new(
        host_port: &'a mut dyn ProjectPackageTransferHostPort,
        media_payload: &'a ImportMediaPayload,
        label: &'static str,
    ) -> Self {
        Self {
            host_port,
            media_payload,
            label,
        }
    }
}

impl ProjectFamilyMediaFileImporter for ProjectPackageMediaWriter<'_> {
    fn write_imported_media_field(
        &mut self,
        project_id: i64,
        owner_kind: &str,
        old_owner_id: i64,
        new_owner_id: i64,
        field: &str,
    ) -> Result<Option<String>, ProjectFamilyMediaImportError> {
        let Some((package_path, bytes)) = self
            .media_payload
            .file(owner_kind, old_owner_id, field)
            .map_err(ProjectFamilyMediaImportError::Write)?
        else {
            return Ok(None);
        };
        let relative_path = imported_project_family_media_path(
            project_id,
            owner_kind,
            new_owner_id,
            field,
            package_path,
        )
        .map_err(ProjectFamilyMediaImportError::Write)?;
        self.host_port
            .write_imported_media_file(&relative_path, bytes, self.label)
            .map_err(ProjectFamilyMediaImportError::Write)?;
        Ok(Some(relative_path))
    }
}

impl VideoStudioProjectImportMediaFileWriter for ProjectPackageMediaWriter<'_> {
    fn write_imported_media_file(
        &mut self,
        project_id: i64,
        owner_kind: &str,
        owner_id: i64,
        field: &str,
        folder: &str,
        stem: &str,
    ) -> Result<Option<String>, VideoStudioProjectImportMediaError> {
        let Some((package_path, bytes)) = self
            .media_payload
            .file(owner_kind, owner_id, field)
            .map_err(VideoStudioProjectImportMediaError::Write)?
        else {
            return Ok(None);
        };
        let extension = required_package_extension(package_path)
            .map_err(VideoStudioProjectImportMediaError::Write)?;
        let relative_path =
            format!("projects/{project_id}/{folder}/{stem}_{owner_id}_{field}.{extension}");
        self.host_port
            .write_imported_media_file(&relative_path, bytes, self.label)
            .map_err(VideoStudioProjectImportMediaError::Write)?;
        Ok(Some(relative_path))
    }
}

pub(crate) async fn import_result_with_file_rollback<
    T,
    Host: ?Sized + ProjectPackageTransferHostPort,
>(
    result: Result<T, AppError>,
    host_port: &mut Host,
) -> Result<T, ProjectPackageTransferError> {
    match result {
        Ok(value) => Ok(value),
        Err(primary) => match host_port.rollback_imported_media_files().await {
            Ok(()) => Err(ProjectPackageTransferError::Application(primary)),
            Err(cleanup_error) => Err(ProjectPackageTransferError::Message(format!(
                "{primary}；{cleanup_error}"
            ))),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use a4n_api_contract::project_transfer::{
        ProjectPackageExportInput, ProjectPackageImportPayload, ProjectPackageTransferHostPort,
    };
    use async_trait::async_trait;

    #[derive(Default)]
    struct TestFileHost {
        rollback_calls: usize,
    }

    #[async_trait]
    impl ProjectPackageTransferHostPort for TestFileHost {
        async fn validate_family_manifest(
            &self,
            _user_id: i64,
            package: &a4n_api_contract::project_transfer::ProjectFamilyPackage,
        ) -> Result<(), a4n_error::AppError> {
            a4n_import_review_core::validate_family_package_manifest(package)
                .map_err(a4n_error::AppError::InvalidArgument)
        }

        async fn rollback_imported_project(
            &self,
            _user_id: i64,
            _project_id: i64,
        ) -> Result<(), String> {
            panic!("file-only transfer test must not delete projects");
        }

        fn write_imported_media_file(
            &mut self,
            _relative_path: &str,
            _bytes: &[u8],
            _label: &str,
        ) -> Result<(), String> {
            Ok(())
        }

        async fn rollback_imported_media_files(&mut self) -> Result<(), String> {
            self.rollback_calls += 1;
            Ok(())
        }

        async fn render_export_package(
            &self,
            _input: ProjectPackageExportInput,
        ) -> Result<Vec<u8>, String> {
            Err("测试 Host 不支持导出".to_string())
        }

        async fn read_import_package(
            &self,
            _package_bytes: Vec<u8>,
            _manifest_path: &str,
            _package_label: &str,
            _manifest_label: &str,
        ) -> Result<ProjectPackageImportPayload, String> {
            Err("测试 Host 不支持导入".to_string())
        }
    }

    #[tokio::test]
    async fn failed_import_rolls_back_written_files_once() {
        let mut host = TestFileHost::default();
        let error = import_result_with_file_rollback::<(), TestFileHost>(
            Err(AppError::InvalidArgument("导入失败".to_string())),
            &mut host,
        )
        .await
        .expect_err("失败导入必须触发文件回滚");

        assert_eq!(host.rollback_calls, 1);
        assert!(error.to_string().contains("导入失败"));
    }

    #[test]
    fn index_import_media_payload_rejects_empty_and_extra_bytes() {
        let entry = MediaFileEntry {
            owner_kind: "media_asset".to_string(),
            owner_id: 1,
            field: "file_path".to_string(),
            original_path: "projects/1/media/file.png".to_string(),
            package_path: "media/media_asset/1/file.png".to_string(),
        };

        let error = index_import_media_payload(
            std::slice::from_ref(&entry),
            HashMap::from([(entry.package_path.clone(), Vec::new())]),
        )
        .expect_err("空媒体字节必须失败");
        assert!(error.contains("内容为空"));

        let error = index_import_media_payload(
            &[entry],
            HashMap::from([
                ("media/media_asset/1/file.png".to_string(), vec![1]),
                ("media/extra.png".to_string(), vec![2]),
            ]),
        )
        .expect_err("清单外媒体字节必须失败");
        assert!(error.contains("清单外字节"));
    }
}
