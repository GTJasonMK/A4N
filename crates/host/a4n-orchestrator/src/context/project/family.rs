use super::super::OrchestratorContext;
use crate::project::{
    ChapterMangaSourceSummary, ProjectFamilyContext, ProjectFamilyExportRows,
    ProjectFamilyExportSelection, ProjectFamilyImportPackage,
    ProjectGeneratedDataResetApplicationResult, ensure_positive_project_id,
    project_family_error_to_app_error, project_family_export_error_to_app_error,
    project_family_import_error_to_app_error, project_reset_error_to_app_error,
};
use crate::project::{
    ExportDerivedProjectPackageApplicationInput, ExportProjectFamilyPackageApplicationInput,
    ExportedProjectPackage, ImportProjectPackageApplicationInput, ProjectFamilyPackage,
    ProjectPackageMediaWriter, ProjectPackageTransferError, ProjectPackageTransferHostPort,
    assemble_project_family_export_package, family_package_from_manifest,
    import_result_with_file_rollback, index_import_media_payload, into_family_import_package,
    project_family_export_media_files, project_package_export_input,
    validate_family_media_manifest,
};
use a4n_db::project::family::import::{
    ProjectFamilyImportMappings, ProjectFamilyMediaFileImporter,
};
use a4n_db::{DbHandle, project::MangaCharacterPortraitRefSummary};
use a4n_domain::collaboration::ProjectAccessRole;
use a4n_domain::project::{ProjectRecord, ProjectSourceMode, ProjectStatus};
use a4n_error::AppError;
use a4n_event::InternalEvent;
use chrono::{Duration, Utc};

#[derive(Clone)]
pub(in crate::context) struct ProjectFamilyApplication {
    database: DbHandle,
}

impl ProjectFamilyApplication {
    pub(in crate::context) fn new(database: DbHandle) -> Self {
        Self { database }
    }

    async fn primary_material_image_ids_for_projects(
        &self,
        project_ids: &[i64],
    ) -> Result<Vec<i64>, AppError> {
        a4n_db::project::primary_material_image_ids_for_projects(
            self.database.executor(),
            project_ids,
        )
        .await
        .map_err(project_family_error_to_app_error)
    }

    async fn derived_project_context(
        &self,
        project_id: i64,
    ) -> Result<ProjectFamilyContext, AppError> {
        a4n_db::project::derived_project_family_context(self.database.executor(), project_id)
            .await
            .map_err(project_family_error_to_app_error)
    }

    async fn project_or_derived_access_ids(
        &self,
        project_id: i64,
    ) -> Result<(i64, Option<i64>), AppError> {
        a4n_db::project::project_or_derived_family_access_ids(self.database.executor(), project_id)
            .await
            .map_err(project_family_error_to_app_error)
    }

    async fn manga_character_portrait_refs(
        &self,
        project_id: i64,
    ) -> Result<Vec<MangaCharacterPortraitRefSummary>, AppError> {
        a4n_db::project::manga_character_portrait_refs(self.database.executor(), project_id)
            .await
            .map_err(project_family_error_to_app_error)
    }

    async fn chapter_manga_source_by_id(
        &self,
        chapter_id: i64,
        project_id: i64,
        require_content: bool,
    ) -> Result<ChapterMangaSourceSummary, AppError> {
        a4n_db::project::chapter_manga_source_by_id(
            self.database.executor(),
            chapter_id,
            project_id,
            require_content,
        )
        .await
        .map_err(project_family_error_to_app_error)
    }

    async fn chapter_manga_source_by_number(
        &self,
        project_id: i64,
        chapter_number: i32,
        require_content: bool,
    ) -> Result<ChapterMangaSourceSummary, AppError> {
        a4n_db::project::chapter_manga_source_by_number(
            self.database.executor(),
            project_id,
            chapter_number,
            require_content,
        )
        .await
        .map_err(project_family_error_to_app_error)
    }

    pub(in crate::context) async fn export_selection(
        &self,
        root_project_id: i64,
        include_derived_projects: bool,
    ) -> Result<ProjectFamilyExportSelection, AppError> {
        a4n_db::project::project_family_export_selection(
            self.database.connection(),
            root_project_id,
            include_derived_projects,
        )
        .await
        .map_err(project_family_export_error_to_app_error)
    }

    pub(in crate::context) async fn derived_export_selection(
        &self,
        derived_project_id: i64,
    ) -> Result<ProjectFamilyExportSelection, AppError> {
        a4n_db::project::derived_project_export_selection(
            self.database.connection(),
            derived_project_id,
        )
        .await
        .map_err(project_family_export_error_to_app_error)
    }

    pub(in crate::context) async fn export_rows(
        &self,
        root_project_id: i64,
        derived_project_ids: &[i64],
        derived_source_snapshot_ids: &[i64],
    ) -> Result<ProjectFamilyExportRows, AppError> {
        a4n_db::project::project_family_export_rows(
            self.database.executor(),
            root_project_id,
            derived_project_ids,
            derived_source_snapshot_ids,
        )
        .await
        .map_err(project_family_export_error_to_app_error)
    }

    pub(in crate::context) async fn import_package_rows(
        &self,
        user_id: i64,
        package: &ProjectFamilyImportPackage,
        media_importer: &mut dyn ProjectFamilyMediaFileImporter,
    ) -> Result<(Vec<ProjectRecord>, ProjectFamilyImportMappings), AppError> {
        a4n_db::project::family::import::import_project_family_package_rows_with_mappings(
            self.database.connection(),
            user_id,
            package,
            media_importer,
        )
        .await
        .map_err(project_family_import_error_to_app_error)
    }

    async fn delete_project_cascade(&self, project_id: i64) -> Result<(), AppError> {
        a4n_db::project::delete::delete_project_cascade_record(self.database.executor(), project_id)
            .await
            .map_err(crate::project_delete_error_to_app_error)
    }

    async fn claim_project_deletion_cleanup(
        &self,
        project_id: Option<i64>,
    ) -> Result<Option<a4n_cleanup_contract::ProjectDeletionCleanupClaim>, AppError> {
        a4n_db::cleanup_outbox::claim_project_deletion_cleanup(self.database.executor(), project_id)
            .await
            .map(|claim| claim.map(Into::into))
            .map_err(AppError::from)
    }

    async fn insert_file_artifact_cleanup_intent(
        &self,
        project_id: i64,
        dedupe_key: String,
        paths: Vec<String>,
    ) -> Result<(), AppError> {
        a4n_db::cleanup_outbox::insert_file_artifact_cleanup_intent(
            self.database.executor(),
            dedupe_key,
            a4n_db::cleanup_outbox::FileArtifactCleanupPayload::new(project_id, paths),
        )
        .await
        .map(|_| ())
        .map_err(AppError::from)
    }

    async fn claim_file_artifact_cleanup(
        &self,
        project_id: Option<i64>,
    ) -> Result<Option<a4n_cleanup_contract::FileArtifactCleanupClaim>, AppError> {
        a4n_db::cleanup_outbox::claim_file_artifact_cleanup(self.database.executor(), project_id)
            .await
            .map(|claim| claim.map(Into::into))
            .map_err(AppError::from)
    }

    async fn claim_generation_cleanup(
        &self,
        project_id: Option<i64>,
    ) -> Result<Option<a4n_cleanup_contract::GenerationCleanupClaim>, AppError> {
        a4n_db::cleanup_outbox::claim_generation_cleanup(self.database.executor(), project_id)
            .await
            .map(|claim| claim.map(Into::into))
            .map_err(AppError::from)
    }

    async fn project_ids_with_incomplete_cleanup(&self) -> Result<Vec<i64>, AppError> {
        a4n_db::cleanup_outbox::project_ids_with_incomplete_cleanup(self.database.executor())
            .await
            .map_err(AppError::from)
    }

    async fn purge_completed_cleanup_audits(&self, limit: usize) -> Result<u64, AppError> {
        a4n_db::cleanup_outbox::purge_completed_cleanup_audits(self.database.executor(), limit)
            .await
            .map_err(AppError::from)
    }

    async fn complete_claimed_cleanup(&self, id: i64, lease_token: &str) -> Result<(), AppError> {
        a4n_db::cleanup_outbox::complete_claimed_cleanup(self.database.executor(), id, lease_token)
            .await
            .map_err(AppError::from)
    }

    async fn complete_claimed_generation_cleanup(
        &self,
        id: i64,
        lease_token: &str,
        outcome: a4n_cleanup_contract::GenerationCleanupOutcome,
    ) -> Result<(), AppError> {
        a4n_db::cleanup_outbox::complete_claimed_generation_cleanup(
            self.database.executor(),
            id,
            lease_token,
            outcome,
        )
        .await
        .map_err(AppError::from)
    }

    async fn observe_claimed_generation_reconcile(
        &self,
        id: i64,
        lease_token: &str,
        retry_after_seconds: i64,
    ) -> Result<a4n_cleanup_contract::GenerationCleanupObservationOutcome, AppError> {
        a4n_db::cleanup_outbox::observe_claimed_generation_reconcile(
            self.database.executor(),
            id,
            lease_token,
            Duration::seconds(retry_after_seconds),
        )
        .await
        .map_err(AppError::from)
    }

    async fn schedule_provider_delete_from_reconcile(
        &self,
        id: i64,
        lease_token: &str,
    ) -> Result<(), AppError> {
        a4n_db::cleanup_outbox::schedule_provider_delete_from_reconcile(
            self.database.executor(),
            id,
            lease_token,
        )
        .await
        .map(|_| ())
        .map_err(AppError::from)
    }

    async fn renew_claimed_cleanup(&self, id: i64, lease_token: &str) -> Result<(), AppError> {
        a4n_db::cleanup_outbox::renew_claimed_cleanup(self.database.executor(), id, lease_token)
            .await
            .map_err(AppError::from)
    }

    async fn retry_claimed_cleanup(
        &self,
        id: i64,
        lease_token: &str,
        error: String,
        retry_after_seconds: i64,
    ) -> Result<(), AppError> {
        a4n_db::cleanup_outbox::retry_claimed_cleanup(
            self.database.executor(),
            id,
            lease_token,
            error,
            Duration::seconds(retry_after_seconds),
        )
        .await
        .map_err(AppError::from)
    }

    async fn retry_or_fail_claimed_generation_cleanup(
        &self,
        id: i64,
        lease_token: &str,
        error: String,
    ) -> Result<a4n_cleanup_contract::GenerationCleanupRetryOutcome, AppError> {
        a4n_db::cleanup_outbox::retry_or_fail_claimed_generation_cleanup(
            self.database.executor(),
            id,
            lease_token,
            error,
        )
        .await
        .map_err(AppError::from)
    }

    async fn unreferenced_media_paths(&self, paths: &[String]) -> Result<Vec<String>, AppError> {
        a4n_db::media::filter_unreferenced_media_paths(self.database.executor(), paths)
            .await
            .map_err(AppError::from)
    }

    async fn media_path_prefix_has_persisted_reference(
        &self,
        prefix: &str,
    ) -> Result<bool, AppError> {
        a4n_db::media::media_path_prefix_has_persisted_reference(self.database.executor(), prefix)
            .await
            .map_err(AppError::from)
    }

    async fn reset_project_generated_data(
        &self,
        project_id: i64,
    ) -> Result<a4n_domain::project_reset::ProjectGeneratedDataResetOutcome, AppError> {
        a4n_db::project::reset::reset_project_generated_data_record(
            self.database.executor(),
            project_id,
        )
        .await
        .map_err(project_reset_error_to_app_error)
    }

    pub(crate) async fn reset_freeform_video_generated_data_records(
        &self,
        project_id: i64,
    ) -> Result<a4n_domain::project_reset::FreeformVideoGeneratedDataResetResult, AppError> {
        a4n_db::project::reset_freeform_video_generated_data_records(
            self.database.executor(),
            project_id,
        )
        .await
        .map_err(crate::freeform_generated_reset_error_to_app_error)
    }
}

impl OrchestratorContext {
    pub(crate) async fn verify_project_or_derived_family_access_validated(
        &self,
        user_id: i64,
        project_id: i64,
    ) -> Result<(), AppError> {
        self.verify_project_or_derived_family_access_for_role_validated(
            user_id,
            project_id,
            ProjectAccessRole::Viewer,
        )
        .await
    }

    pub(crate) async fn verify_project_or_derived_family_editor_validated(
        &self,
        user_id: i64,
        project_id: i64,
    ) -> Result<(), AppError> {
        self.verify_project_or_derived_family_access_for_role_validated(
            user_id,
            project_id,
            ProjectAccessRole::Editor,
        )
        .await
    }

    pub(crate) async fn verify_project_or_derived_family_access_for_role_validated(
        &self,
        user_id: i64,
        project_id: i64,
        required: ProjectAccessRole,
    ) -> Result<(), AppError> {
        let (project_id, root_project_id) = self
            .project_family
            .project_or_derived_access_ids(project_id)
            .await?;
        if let Some(root_project_id) = root_project_id {
            return self
                .verify_project_permissions(&[project_id, root_project_id], user_id, required)
                .await;
        }
        self.verify_project_permission(project_id, user_id, required)
            .await
            .map(|_| ())
    }

    pub(crate) async fn derived_project_family_editor_context_validated(
        &self,
        user_id: i64,
        project_id: i64,
    ) -> Result<ProjectFamilyContext, AppError> {
        let context = self.derived_project_family_context(project_id).await?;
        let (project_result, root_project_result) = futures::join!(
            self.verify_project_permission(context.project.id, user_id, ProjectAccessRole::Editor),
            self.verify_project_permission(
                context.root_project.id,
                user_id,
                ProjectAccessRole::Editor
            ),
        );
        project_result?;
        root_project_result?;
        Ok(context)
    }

    pub(crate) async fn primary_material_image_ids_for_projects(
        &self,
        project_ids: &[i64],
    ) -> Result<Vec<i64>, AppError> {
        self.project_family
            .primary_material_image_ids_for_projects(project_ids)
            .await
    }

    pub(crate) async fn derived_project_family_context(
        &self,
        project_id: i64,
    ) -> Result<ProjectFamilyContext, AppError> {
        self.project_family
            .derived_project_context(project_id)
            .await
    }

    pub(crate) async fn manga_character_portrait_refs(
        &self,
        project_id: i64,
    ) -> Result<Vec<MangaCharacterPortraitRefSummary>, AppError> {
        self.project_family
            .manga_character_portrait_refs(project_id)
            .await
    }

    pub(crate) async fn chapter_manga_source_by_id(
        &self,
        chapter_id: i64,
        project_id: i64,
        require_content: bool,
    ) -> Result<ChapterMangaSourceSummary, AppError> {
        self.project_family
            .chapter_manga_source_by_id(chapter_id, project_id, require_content)
            .await
    }

    pub(crate) async fn chapter_manga_source_by_number(
        &self,
        project_id: i64,
        chapter_number: i32,
        require_content: bool,
    ) -> Result<ChapterMangaSourceSummary, AppError> {
        self.project_family
            .chapter_manga_source_by_number(project_id, chapter_number, require_content)
            .await
    }

    /// 校验项目 ID 后级联删除项目记录。
    pub(crate) async fn delete_project_cascade_validated(
        &self,
        project_id: i64,
    ) -> Result<(), AppError> {
        ensure_positive_project_id(project_id)?;
        self.project_family.delete_project_cascade(project_id).await
    }

    pub(crate) async fn claim_project_deletion_cleanup(
        &self,
        project_id: Option<i64>,
    ) -> Result<Option<a4n_cleanup_contract::ProjectDeletionCleanupClaim>, AppError> {
        self.project_family
            .claim_project_deletion_cleanup(project_id)
            .await
    }

    pub(crate) async fn insert_file_artifact_cleanup_intent(
        &self,
        project_id: i64,
        dedupe_key: String,
        paths: Vec<String>,
    ) -> Result<(), AppError> {
        self.project_family
            .insert_file_artifact_cleanup_intent(project_id, dedupe_key, paths)
            .await
    }

    pub(crate) async fn claim_file_artifact_cleanup(
        &self,
        project_id: Option<i64>,
    ) -> Result<Option<a4n_cleanup_contract::FileArtifactCleanupClaim>, AppError> {
        self.project_family
            .claim_file_artifact_cleanup(project_id)
            .await
    }

    pub(crate) async fn claim_generation_cleanup(
        &self,
        project_id: Option<i64>,
    ) -> Result<Option<a4n_cleanup_contract::GenerationCleanupClaim>, AppError> {
        self.project_family
            .claim_generation_cleanup(project_id)
            .await
    }

    pub(crate) async fn project_ids_with_incomplete_cleanup(&self) -> Result<Vec<i64>, AppError> {
        self.project_family
            .project_ids_with_incomplete_cleanup()
            .await
    }

    pub(crate) async fn purge_completed_cleanup_audits(
        &self,
        limit: usize,
    ) -> Result<u64, AppError> {
        self.project_family
            .purge_completed_cleanup_audits(limit)
            .await
    }

    pub(crate) async fn complete_claimed_cleanup(
        &self,
        id: i64,
        lease_token: &str,
    ) -> Result<(), AppError> {
        self.project_family
            .complete_claimed_cleanup(id, lease_token)
            .await
    }

    pub(crate) async fn complete_claimed_generation_cleanup(
        &self,
        id: i64,
        lease_token: &str,
        outcome: a4n_cleanup_contract::GenerationCleanupOutcome,
    ) -> Result<(), AppError> {
        self.project_family
            .complete_claimed_generation_cleanup(id, lease_token, outcome)
            .await
    }

    pub(crate) async fn observe_claimed_generation_reconcile(
        &self,
        id: i64,
        lease_token: &str,
        retry_after_seconds: i64,
    ) -> Result<a4n_cleanup_contract::GenerationCleanupObservationOutcome, AppError> {
        self.project_family
            .observe_claimed_generation_reconcile(id, lease_token, retry_after_seconds)
            .await
    }

    pub(crate) async fn schedule_provider_delete_from_reconcile(
        &self,
        id: i64,
        lease_token: &str,
    ) -> Result<(), AppError> {
        self.project_family
            .schedule_provider_delete_from_reconcile(id, lease_token)
            .await
    }

    pub(crate) async fn renew_claimed_cleanup(
        &self,
        id: i64,
        lease_token: &str,
    ) -> Result<(), AppError> {
        self.project_family
            .renew_claimed_cleanup(id, lease_token)
            .await
    }

    pub(crate) async fn retry_claimed_cleanup(
        &self,
        id: i64,
        lease_token: &str,
        error: String,
        retry_after_seconds: i64,
    ) -> Result<(), AppError> {
        self.project_family
            .retry_claimed_cleanup(id, lease_token, error, retry_after_seconds)
            .await
    }

    pub(crate) async fn retry_or_fail_claimed_generation_cleanup(
        &self,
        id: i64,
        lease_token: &str,
        error: String,
    ) -> Result<a4n_cleanup_contract::GenerationCleanupRetryOutcome, AppError> {
        self.project_family
            .retry_or_fail_claimed_generation_cleanup(id, lease_token, error)
            .await
    }

    pub(crate) async fn unreferenced_media_paths(
        &self,
        paths: &[String],
    ) -> Result<Vec<String>, AppError> {
        self.project_family.unreferenced_media_paths(paths).await
    }

    pub(crate) async fn media_path_prefix_has_persisted_reference(
        &self,
        prefix: &str,
    ) -> Result<bool, AppError> {
        self.project_family
            .media_path_prefix_has_persisted_reference(prefix)
            .await
    }

    /// 按项目类型路由生成数据重置（标准 / freeform），含状态变更事件。
    pub(crate) async fn reset_project_generated_data_validated(
        &self,
        project_id: i64,
    ) -> Result<ProjectGeneratedDataResetApplicationResult, AppError> {
        ensure_positive_project_id(project_id)?;
        let project = self
            .project_by_id(project_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("项目不存在: {project_id}")))?;
        if project
            .source_mode()
            .map_err(|error| AppError::InvalidArgument(format!("项目 {project_id}: {error}")))?
            == ProjectSourceMode::Freeform
        {
            let result = self
                .project_family
                .reset_freeform_video_generated_data_records(project_id)
                .await?;
            return Ok(ProjectGeneratedDataResetApplicationResult::Freeform { result });
        }
        let outcome = self
            .project_family
            .reset_project_generated_data(project_id)
            .await?;
        if outcome.previous_status != ProjectStatus::Draft {
            self.publish_internal_event(InternalEvent::ProjectStatusChanged {
                project_id,
                from: outcome.previous_status,
                to: ProjectStatus::Draft,
                timestamp: Utc::now().naive_utc(),
            })?;
        }
        Ok(ProjectGeneratedDataResetApplicationResult::Standard(
            outcome,
        ))
    }
}

impl OrchestratorContext {
    pub(crate) async fn export_project_family_package_validated<Host>(
        &self,
        input: ExportProjectFamilyPackageApplicationInput,
        host_port: &Host,
    ) -> Result<ExportedProjectPackage, ProjectPackageTransferError>
    where
        Host: ProjectPackageTransferHostPort + ?Sized,
    {
        self.verify_project_permission(
            input.root_project_id,
            input.user_id,
            ProjectAccessRole::Owner,
        )
        .await?;
        let selection = self
            .project_family
            .export_selection(input.root_project_id, input.include_derived_projects)
            .await?;
        let project = selection.root.clone();
        let package = self
            .assemble_project_family_transfer_package(selection, "project_family")
            .await?;
        let host_input = project_package_export_input(
            &package,
            &package.media_files,
            crate::project::FAMILY_PACKAGE_MANIFEST_PATH,
            "项目族清单",
            "项目族导出包",
        )?;
        let package_bytes = host_port
            .render_export_package(host_input)
            .await
            .map_err(ProjectPackageTransferError::Message)?;
        Ok(ExportedProjectPackage {
            project_title: project.title,
            package_bytes,
        })
    }

    pub(crate) async fn export_derived_project_package_validated<Host>(
        &self,
        input: ExportDerivedProjectPackageApplicationInput,
        host_port: &Host,
    ) -> Result<ExportedProjectPackage, ProjectPackageTransferError>
    where
        Host: ProjectPackageTransferHostPort + ?Sized,
    {
        self.verify_project_permission(
            input.derived_project_id,
            input.user_id,
            ProjectAccessRole::Owner,
        )
        .await?;
        let selection = self
            .project_family
            .derived_export_selection(input.derived_project_id)
            .await?;
        let project = selection.derived_projects.first().cloned().ok_or_else(|| {
            ProjectPackageTransferError::Message("派生项目导出选择为空".to_string())
        })?;
        let package = self
            .assemble_project_family_transfer_package(selection, "derived_project")
            .await?;
        let host_input = project_package_export_input(
            &package,
            &package.media_files,
            crate::project::FAMILY_PACKAGE_MANIFEST_PATH,
            "项目族清单",
            "项目族导出包",
        )?;
        let package_bytes = host_port
            .render_export_package(host_input)
            .await
            .map_err(ProjectPackageTransferError::Message)?;
        Ok(ExportedProjectPackage {
            project_title: project.title,
            package_bytes,
        })
    }

    pub(crate) async fn import_project_family_package_validated(
        &self,
        input: ImportProjectPackageApplicationInput,
        host_port: &mut dyn ProjectPackageTransferHostPort,
    ) -> Result<Vec<ProjectRecord>, ProjectPackageTransferError> {
        if input.package_bytes.is_empty() {
            return Err(ProjectPackageTransferError::Message(
                "项目族导入包不能为空".to_string(),
            ));
        }
        let read_package = host_port
            .read_import_package(
                input.package_bytes,
                crate::project::FAMILY_PACKAGE_MANIFEST_PATH,
                "项目族导入包",
                "项目族清单",
            )
            .await
            .map_err(ProjectPackageTransferError::Message)?;
        let mut media_bytes = read_package.media_bytes;
        let package = family_package_from_manifest(
            read_package.manifest,
            &mut Default::default(),
            &mut media_bytes,
            0,
        )
        .map_err(ProjectPackageTransferError::Message)?;
        let media_payload = index_import_media_payload(&package.media_files, media_bytes)
            .map_err(ProjectPackageTransferError::Message)?;
        host_port
            .validate_family_manifest(input.user_id, &package)
            .await?;
        validate_family_media_manifest(&package, &media_payload)
            .map_err(AppError::InvalidArgument)?;
        let import_package = into_family_import_package(package);
        let import_result = {
            let mut importer =
                ProjectPackageMediaWriter::new(host_port, &media_payload, "项目族包媒体文件");
            self.project_family
                .import_package_rows(input.user_id, &import_package, &mut importer)
                .await
                .map(|(projects, _)| projects)
        };
        import_result_with_file_rollback(import_result, host_port).await
    }

    async fn assemble_project_family_transfer_package(
        &self,
        selection: ProjectFamilyExportSelection,
        mode: &str,
    ) -> Result<ProjectFamilyPackage, ProjectPackageTransferError> {
        let derived_project_ids = selection
            .derived_projects
            .iter()
            .map(|project| project.id)
            .collect::<Vec<_>>();
        let derived_source_snapshot_ids = selection
            .derived_projects
            .iter()
            .filter_map(|project| project.source_snapshot_id)
            .collect::<Vec<_>>();
        let export_rows = self
            .project_family
            .export_rows(
                selection.root.id,
                &derived_project_ids,
                &derived_source_snapshot_ids,
            )
            .await?;
        let media_files = project_family_export_media_files(&export_rows)?;
        assemble_project_family_export_package(
            selection.root,
            selection.derived_projects,
            mode,
            export_rows,
            media_files,
        )
        .map_err(ProjectPackageTransferError::Message)
    }
}
