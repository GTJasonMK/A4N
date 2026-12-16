use a4n_db::{
    manga::{self, MangaPipelineArtifactProjectionUpdate},
    project::{PrepareStandaloneComicSourceDbInput, StandaloneComicSourceDbError},
};
use a4n_domain::{
    collaboration::ProjectAccessRole,
    manga::{
        MangaPagePromptRecord, MangaPipelineArtifactDraft, MangaPipelineArtifactStage,
        MangaReferenceBindingAction,
    },
    project::required_text,
    source_text_hash,
};
use a4n_manga_record_worker_contract::{
    BindMangaReferenceImageInput, DeleteMangaPageInput, DeleteMangaPipelineArtifactInput,
    DeleteMangaPromptInput, MANGA_RECORD_DELETE_OPERATION, MANGA_REFERENCE_BIND_OPERATION,
    MANGA_SOURCE_PREPARE_OPERATION, MangaPagePromptSummary, MangaRecordDeletion,
    MangaRecordDeletionAck, MangaStandaloneSourceSummary, PrepareStandaloneComicSourceInput,
};
use a4n_worker_contract::WorkerEnvelope;

use super::{
    WorkerState,
    protocol::{WorkerFailure, manga_error, serialization_error, validate_request},
    reference_bindings::mutate_reference_asset_in_pipeline_layout,
};

impl WorkerState {
    pub(super) async fn prepare_standalone_source(
        &self,
        request: WorkerEnvelope<PrepareStandaloneComicSourceInput>,
    ) -> Result<MangaStandaloneSourceSummary, WorkerFailure> {
        validate_request(&request, MANGA_SOURCE_PREPARE_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        let project_id = request.require_project_scope(request.payload.project_id)?;
        let input = request.payload;
        let db = self.database.executor();
        a4n_db::collaboration::verify_project_permission(
            db,
            project_id,
            user_id,
            ProjectAccessRole::Editor,
        )
        .await
        .map_err(a4n_worker_db_adapter::map_collaboration_db_error)?;
        let chapter = a4n_db::project::prepare_standalone_comic_source_chapter(
            db,
            PrepareStandaloneComicSourceDbInput {
                project_id,
                asset_id: input.asset_id,
                version: input.version,
                start_section: input.start_section,
                end_section: input.end_section,
            },
        )
        .await
        .map_err(|error| match error {
            StandaloneComicSourceDbError::InvalidArgument(message) => {
                WorkerFailure::invalid_request(message)
            }
            StandaloneComicSourceDbError::InvalidState(message) => WorkerFailure::conflict(message),
            StandaloneComicSourceDbError::NotFound(message) => WorkerFailure::not_found(message),
            StandaloneComicSourceDbError::Forbidden(message) => {
                WorkerFailure::unauthorized(message)
            }
            StandaloneComicSourceDbError::Database(error) => {
                a4n_worker_db_adapter::map_database_error(error)
            }
        })?;
        Ok(MangaStandaloneSourceSummary {
            chapter_id: chapter.id,
            chapter_number: chapter.chapter_number,
            title: chapter.title,
            content_sha256: source_text_hash(&chapter.content),
            content: chapter.content,
            asset_id: input.asset_id,
            version: input.version,
            start_section: input.start_section,
            end_section: input.end_section,
        })
    }

    pub(super) async fn delete_record(
        &self,
        request: WorkerEnvelope<MangaRecordDeletion>,
    ) -> Result<MangaRecordDeletionAck, WorkerFailure> {
        validate_request(&request, MANGA_RECORD_DELETE_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        match &request.payload {
            MangaRecordDeletion::Artifact(input) => {
                request.require_project_scope(input.project_id)?;
                self.writable_source(
                    user_id,
                    input.project_id,
                    input.chapter_id,
                    "删除漫画阶段产物",
                )
                .await?;
                self.delete_artifact_outputs(input.clone()).await?;
            }
            MangaRecordDeletion::Chapter(input) => {
                request.require_project_scope(input.project_id)?;
                self.writable_source(user_id, input.project_id, input.chapter_id, "删除漫画产物")
                    .await?;
                manga::delete_manga_prompts_by_chapter(
                    self.database.executor(),
                    input.project_id,
                    input.chapter_id,
                )
                .await
                .map_err(manga_error)?;
            }
            MangaRecordDeletion::Page(input) => {
                request.require_project_scope(input.project_id)?;
                self.delete_orphan_page(user_id, input).await?;
            }
            MangaRecordDeletion::Prompt(input) => {
                self.delete_prompt(user_id, input, request.project_id)
                    .await?;
            }
        }
        Ok(MangaRecordDeletionAck {})
    }

    async fn delete_orphan_page(
        &self,
        user_id: i64,
        input: &DeleteMangaPageInput,
    ) -> Result<(), WorkerFailure> {
        self.writable_source(
            user_id,
            input.project_id,
            input.chapter_id,
            "删除已移出分页计划的漫画页面",
        )
        .await?;
        manga::delete_manga_page_by_number(
            self.database.executor(),
            input.project_id,
            input.chapter_id,
            i32::try_from(input.page_number)
                .map_err(|_| WorkerFailure::invalid_request("漫画页码超出范围"))?,
        )
        .await
        .map_err(manga_error)
    }

    async fn delete_prompt(
        &self,
        user_id: i64,
        input: &DeleteMangaPromptInput,
        project_scope: Option<i64>,
    ) -> Result<(), WorkerFailure> {
        let prompt =
            required_prompt(self.database.executor(), input.prompt_id, project_scope).await?;
        self.writable_source(
            user_id,
            prompt.project_id,
            prompt.chapter_id,
            "删除漫画绘图提示词",
        )
        .await?;
        let page_number = u32::try_from(prompt.page_number)
            .map_err(|_| WorkerFailure::invalid_request("漫画页码无效"))?;
        let stage = MangaPipelineArtifactStage::DrawingPrompt;
        let plan = manga::manga_pipeline_artifact_deletion_plan(
            self.database.executor(),
            prompt.project_id,
            prompt.chapter_id,
            stage,
            Some(page_number),
        )
        .await
        .map_err(manga_error)?;
        self.delete_artifact_outputs(DeleteMangaPipelineArtifactInput {
            project_id: prompt.project_id,
            chapter_id: prompt.chapter_id,
            stage,
            page_number: Some(page_number),
            expected_impact_fingerprint: plan.fingerprint,
        })
        .await
    }

    pub(super) async fn bind_reference_image(
        &self,
        request: WorkerEnvelope<BindMangaReferenceImageInput>,
    ) -> Result<MangaPagePromptSummary, WorkerFailure> {
        validate_request(&request, MANGA_REFERENCE_BIND_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        let input = request.payload;
        let character_name = required_text(&input.character_name, "角色名称")
            .map_err(WorkerFailure::invalid_request)?;
        let prompt = required_prompt(
            self.database.executor(),
            input.prompt_id,
            request.project_id,
        )
        .await?;
        let operation = match input.action {
            MangaReferenceBindingAction::AddUserImage => "添加漫画用户参考图",
            MangaReferenceBindingAction::RemoveUserImage => "移除漫画用户参考图",
        };
        let source = self
            .writable_source(user_id, prompt.project_id, prompt.chapter_id, operation)
            .await?;
        let db = self.database.executor();
        let asset = match input.action {
            MangaReferenceBindingAction::RemoveUserImage => None,
            MangaReferenceBindingAction::AddUserImage => Some(
                manga::manga_reference_bound_asset(
                    db,
                    prompt.project_id,
                    input.asset_kind,
                    input.asset_id,
                )
                .await
                .map_err(manga_error)?,
            ),
        };
        let layout = a4n_manga_core::manga_page_pipeline_layout(
            prompt.id,
            prompt.page_number,
            prompt.layout.as_ref(),
        )
        .map_err(WorkerFailure::invalid_request)?;
        let layout = mutate_reference_asset_in_pipeline_layout(
            layout,
            character_name,
            input.asset_kind,
            input.asset_id,
            input.action,
            asset,
        )
        .map_err(WorkerFailure::invalid_request)?;
        let page_number = u32::try_from(prompt.page_number)
            .map_err(|_| WorkerFailure::invalid_request("漫画页码无效"))?;
        let stage = MangaPipelineArtifactStage::ReferenceBindings;
        let existing = manga::manga_pipeline_artifact(
            db,
            prompt.project_id,
            prompt.chapter_id,
            stage,
            Some(page_number),
        )
        .await
        .map_err(manga_error)?;
        let expected_updated_at = prompt.updated_at.to_string();
        let project_id = prompt.project_id;
        let chapter_id = prompt.chapter_id;
        manga::save_manga_pipeline_artifact_with_projection(
            db,
            MangaPipelineArtifactDraft {
                project_id,
                chapter_id,
                stage,
                page_number: Some(page_number),
                input_fingerprint: existing.as_ref().map_or_else(
                    || {
                        source_text_hash(&format!(
                            "manual:reference_bindings:{}:{page_number}",
                            source_text_hash(&source.content),
                        ))
                    },
                    |artifact| artifact.input_fingerprint.clone(),
                ),
                payload: serde_json::to_value(&layout.reference_bindings)
                    .map_err(serialization_error)?,
                stale: existing.as_ref().is_some_and(|artifact| artifact.stale),
            },
            Some(MangaPipelineArtifactProjectionUpdate {
                page_prompt: prompt,
                layout: serde_json::to_value(layout).map_err(serialization_error)?,
                expected_updated_at,
            }),
            chrono::Utc::now().naive_utc(),
        )
        .await
        .map_err(manga_error)?;
        let prompt = required_prompt(db, input.prompt_id, Some(project_id)).await?;
        prompt_summary(db, &prompt).await
    }
}

pub(super) async fn prompt_summary(
    db: &impl a4n_db::DbExecutor,
    prompt: &MangaPagePromptRecord,
) -> Result<MangaPagePromptSummary, WorkerFailure> {
    let (project_id, chapter_id) = (prompt.project_id, prompt.chapter_id);
    let artifacts = manga::manga_pipeline_artifact_metadata_by_chapter(db, project_id, chapter_id)
        .await
        .map_err(manga_error)?;
    let mut summary = a4n_manga_core::manga_page_prompt_summary(prompt)
        .map_err(WorkerFailure::invalid_request)?;
    summary.stale_stages = a4n_manga_core::manga_page_prompt_stale_stages_from_list_metadata(
        prompt.id,
        prompt.page_number,
        &artifacts,
    )
    .map_err(WorkerFailure::invalid_request)?;
    Ok(summary)
}

pub(super) async fn required_prompt(
    db: &impl a4n_db::DbExecutor,
    prompt_id: i64,
    project_scope: Option<i64>,
) -> Result<MangaPagePromptRecord, WorkerFailure> {
    WorkerFailure::require_positive_id(prompt_id, "漫画提示词 ID")?;
    let prompt = manga::manga_page_prompt_by_id(db, prompt_id)
        .await
        .map_err(manga_error)?
        .ok_or_else(|| WorkerFailure::not_found("整页漫画提示词不存在"))?;
    if project_scope.is_some_and(|project_id| project_id != prompt.project_id) {
        return Err(WorkerFailure::invalid_request(
            "worker scope project_id 与漫画提示词不一致",
        ));
    }
    Ok(prompt)
}
