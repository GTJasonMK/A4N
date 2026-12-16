use a4n_db::{manga, project};
use a4n_domain::collaboration::ProjectAccessRole;
use a4n_manga_record_worker_contract::{
    MANGA_PIPELINE_CHECK_STAGE_OPERATION, MANGA_PIPELINE_SOURCE_OPERATION, MangaPipelineSource,
    MangaPipelineSourceInput, MangaPipelineStageInput, WorkerEnvelope,
};
use a4n_worker_db_adapter::{map_app_error, map_project_family_db_error};

use crate::{
    WorkerState,
    access::verify_manga_access,
    protocol::{WorkerFailure, manga_error, validate_request},
};

use super::MangaPipelineArtifactStage;

#[cfg(test)]
mod tests;

impl WorkerState {
    pub(crate) async fn prepare_pipeline_source(
        &self,
        request: WorkerEnvelope<MangaPipelineSourceInput>,
    ) -> Result<MangaPipelineSource, WorkerFailure> {
        validate_request(&request, MANGA_PIPELINE_SOURCE_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        let project_id = request.require_project_scope(request.payload.project_id)?;
        let db = self.database.executor();
        verify_manga_access(db, project_id, user_id, ProjectAccessRole::Editor).await?;

        let source = project::chapter_manga_source_by_number(
            db,
            project_id,
            request.payload.chapter_number,
            true,
        )
        .await
        .map_err(map_project_family_db_error)?;
        a4n_manga_core::validate_manga_source_write(
            &source.status,
            source.chapter_number,
            "启动漫画流水线",
        )
        .map_err(WorkerFailure::invalid_request)?;
        let (portraits, images) = manga_pipeline_references(db, project_id, source.chapter_id)
            .await
            .map_err(map_app_error)?;
        Ok(MangaPipelineSource {
            chapter_id: source.chapter_id,
            fingerprint: a4n_manga_core::manga_pipeline_run_fingerprint(
                &source.content,
                &portraits,
                &images,
                request.payload.run_stage,
            ),
        })
    }

    pub(crate) async fn check_new_stage(
        &self,
        request: WorkerEnvelope<MangaPipelineStageInput>,
    ) -> Result<(), WorkerFailure> {
        validate_request(&request, MANGA_PIPELINE_CHECK_STAGE_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        let project_id = request.require_project_scope(request.payload.project_id)?;
        let MangaPipelineStageInput {
            chapter_id,
            stage,
            page_number,
            ..
        } = request.payload;
        let db = self.database.executor();
        verify_manga_access(db, project_id, user_id, ProjectAccessRole::Editor).await?;
        if manga::manga_pipeline_artifact(db, project_id, chapter_id, stage, page_number)
            .await
            .map_err(manga_error)?
            .is_some()
        {
            return Err(map_app_error(
                a4n_manga_core::pipeline::manga_stage_output_exists_error(stage, page_number),
            ));
        }
        if stage == MangaPipelineArtifactStage::Image {
            let page = page_number
                .and_then(|page| i32::try_from(page).ok())
                .filter(|page| *page > 0)
                .ok_or_else(|| WorkerFailure::invalid_request("页级漫画步骤必须指定有效页码"))?;
            if manga::manga_page_prompt_for_image_generation(db, project_id, chapter_id, page)
                .await
                .map_err(manga_error)?
                .is_some_and(|prompt| prompt.generated_image_id.is_some())
            {
                return Err(WorkerFailure::conflict(format!(
                    "manga_page_image_exists: 第 {page} 页已有成图，请先删除后再生成",
                )));
            }
        }
        Ok(())
    }
}

pub(super) async fn manga_pipeline_references(
    db: &impl a4n_db::DbExecutor,
    project_id: i64,
    chapter_id: i64,
) -> Result<
    (
        Vec<project::MangaCharacterPortraitRefSummary>,
        Vec<a4n_domain::media::GeneratedImageRecord>,
    ),
    a4n_error::AppError,
> {
    let (portraits, images) = futures::join!(
        project::manga_character_portrait_refs(db, project_id),
        manga::manga_reference_candidate_images(db, project_id, chapter_id),
    );
    Ok((portraits?, images?))
}
