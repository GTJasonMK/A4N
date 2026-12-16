use a4n_db::manga::MangaPipelineArtifactProjectionReset;
use a4n_domain::{
    collaboration::ProjectAccessRole,
    manga::{MangaPipelineArtifactRecord, MangaPipelineArtifactStage},
    source_text_hash,
};
use a4n_manga_record_worker_contract::{
    DeleteMangaPipelineArtifactInput, MANGA_ARTIFACT_LIST_OPERATION,
    MANGA_DELETION_PREVIEW_OPERATION, MangaChapterInput, MangaPipelineArtifactDeletionPreview,
    PreviewMangaPipelineArtifactDeletionInput,
};
use a4n_worker_contract::WorkerEnvelope;

use super::{
    WorkerState,
    access::verify_manga_access,
    protocol::{WorkerFailure, manga_error, validate_request},
};
use a4n_api_contract::manga::MangaPipelineArtifactDeletionItem;

impl WorkerState {
    pub(super) async fn list_artifacts(
        &self,
        request: WorkerEnvelope<MangaChapterInput>,
    ) -> Result<Vec<MangaPipelineArtifactRecord>, WorkerFailure> {
        validate_request(&request, MANGA_ARTIFACT_LIST_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        let project_id = request.require_project_scope(request.payload.project_id)?;
        let chapter_id = request.payload.chapter_id;
        verify_manga_access(
            self.database.executor(),
            project_id,
            user_id,
            ProjectAccessRole::Viewer,
        )
        .await?;
        let source = self.chapter_source(project_id, chapter_id).await?;
        let db = self.database.executor();
        let mut artifacts =
            a4n_db::manga::manga_pipeline_artifacts_by_chapter(db, project_id, chapter_id)
                .await
                .map_err(manga_error)?;
        if let Some(artifact) = artifacts
            .iter_mut()
            .find(|artifact| artifact.stage == MangaPipelineArtifactStage::Preprocessing)
        {
            let portraits = a4n_db::project::manga_character_portrait_refs(db, project_id)
                .await
                .map_err(a4n_worker_db_adapter::map_project_family_db_error)?;
            let input_fingerprint = a4n_domain::manga::manga_preprocessing_input_fingerprint(
                &source_text_hash(&source.content),
                source.chapter_number,
                &a4n_domain::manga::manga_reference_assets_json(&portraits),
            );
            artifact.stale |= artifact.input_fingerprint != input_fingerprint;
        }
        Ok(artifacts)
    }

    pub(super) async fn preview_artifact_deletion(
        &self,
        request: WorkerEnvelope<PreviewMangaPipelineArtifactDeletionInput>,
    ) -> Result<MangaPipelineArtifactDeletionPreview, WorkerFailure> {
        validate_request(&request, MANGA_DELETION_PREVIEW_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        request.require_project_scope(request.payload.project_id)?;
        let input = request.payload;
        self.writable_source(
            user_id,
            input.project_id,
            input.chapter_id,
            "预览漫画阶段产物删除",
        )
        .await?;
        let db = self.database.executor();
        let plan = a4n_db::manga::manga_pipeline_artifact_deletion_plan(
            db,
            input.project_id,
            input.chapter_id,
            input.stage,
            input.page_number,
        )
        .await
        .map_err(manga_error)?;
        if let Some(page_number) = input.page_number {
            let page_number = i32::try_from(page_number)
                .map_err(|_| WorkerFailure::invalid_request("漫画页码超出范围"))?;
            if a4n_db::manga::manga_page_prompt_for_image_generation(
                db,
                input.project_id,
                input.chapter_id,
                page_number,
            )
            .await
            .map_err(manga_error)?
            .is_none()
            {
                return Err(WorkerFailure::not_found("漫画页面不存在"));
            }
        }
        let target = plan
            .artifacts
            .iter()
            .find(|artifact| {
                artifact.stage == input.stage && artifact.page_number == input.page_number
            })
            .map(|artifact| artifact.id);
        Ok(MangaPipelineArtifactDeletionPreview {
            fingerprint: plan.fingerprint,
            target: MangaPipelineArtifactDeletionItem {
                artifact_id: target,
                stage: input.stage,
                page_number: input.page_number,
            },
            downstream: plan
                .artifacts
                .iter()
                .filter(|artifact| Some(artifact.id) != target)
                .map(|artifact| MangaPipelineArtifactDeletionItem {
                    artifact_id: Some(artifact.id),
                    stage: artifact.stage,
                    page_number: artifact.page_number,
                })
                .collect(),
        })
    }

    pub(super) async fn delete_artifact_outputs(
        &self,
        input: DeleteMangaPipelineArtifactInput,
    ) -> Result<(), WorkerFailure> {
        let db = self.database.executor();
        let mut resets = Vec::new();
        let clear_image = input.stage == MangaPipelineArtifactStage::Image
            || MangaPipelineArtifactStage::Image.depends_on(input.stage);
        let prompts =
            a4n_db::manga::manga_page_prompts_by_chapter(db, input.project_id, input.chapter_id)
                .await
                .map_err(manga_error)?;
        if let Some(page_number) = input.page_number {
            if !input.stage.page_scoped() {
                return Err(WorkerFailure::invalid_request("章节级漫画阶段不能指定页码"));
            }
            let page = i32::try_from(page_number)
                .ok()
                .filter(|page| *page > 0)
                .ok_or_else(|| WorkerFailure::invalid_request("页级漫画阶段必须指定正整数页码"))?;
            if !prompts.iter().any(|prompt| prompt.page_number == page) {
                return Err(WorkerFailure::not_found("漫画页面不存在"));
            }
        }
        for prompt in prompts {
            let page_number = u32::try_from(prompt.page_number)
                .map_err(|_| WorkerFailure::invalid_request("漫画页面页码无效"))?;
            if input.page_number.is_some_and(|page| page != page_number) {
                continue;
            }
            let mut layout = a4n_manga_core::manga_page_pipeline_layout(
                prompt.id,
                prompt.page_number,
                prompt.layout.as_ref(),
            )
            .map_err(WorkerFailure::invalid_request)?;
            layout.clear_deleted_stage(input.stage);
            layout
                .validate(page_number)
                .map_err(|error| WorkerFailure::invalid_request(error.to_string()))?;
            let image_prompt = layout
                .pipeline
                .drawing_prompt
                .as_ref()
                .map(|prompt| prompt.image_prompt.clone())
                .unwrap_or_default();
            let expected_layout = prompt
                .layout
                .ok_or_else(|| WorkerFailure::invalid_request("漫画页面缺少 layout"))?;
            resets.push(MangaPipelineArtifactProjectionReset {
                page_prompt_id: prompt.id,
                page_number,
                expected_layout,
                expected_generated_image_id: prompt.generated_image_id,
                layout: serde_json::to_value(layout)
                    .map_err(super::protocol::serialization_error)?,
                image_prompt,
                clear_generated_image: clear_image,
            });
        }
        a4n_db::manga::delete_manga_pipeline_artifact(
            db,
            input.project_id,
            input.chapter_id,
            input.stage,
            input.page_number,
            &input.expected_impact_fingerprint,
            &resets,
        )
        .await
        .map_err(manga_error)?;
        Ok(())
    }
}
