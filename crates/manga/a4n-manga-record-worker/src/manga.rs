use crate::pipeline_session::MangaHost;
use a4n_api_contract::manga::{
    MangaPipelineArtifactStage, MangaPipelinePreviewStep, MangaPipelineWorkflowInput,
};
use a4n_db::project::MangaCharacterPortraitRefSummary;
use a4n_domain::{collaboration::ProjectAccessRole, media::GeneratedImageRecord};
use a4n_error::AppError;
use a4n_manga_core::pipeline::{is_manga_visual_design_range, validate_manga_page_scope};
use a4n_manga_record_worker_contract::{
    MANGA_PIPELINE_BEGIN_WORKFLOW_OPERATION, MangaInspectionKind, MangaPipelineInspection,
    MangaPipelineResult,
};

use crate::{WorkerState, access::verify_manga_access, protocol::WorkerFailure};

mod admission;
mod layout_rules;
mod output_sync;
mod pipeline;
mod reference_assets;
use a4n_manga_core::pipeline::adaptation as adaptation_projection;

#[cfg(test)]
mod tests;

pub(crate) struct MangaPipelineRequestPreviewInput<'a> {
    pub chapter_id: i64,
    pub project_id: i64,
    pub page_number: Option<u32>,
    pub host: &'a MangaHost,
    pub character_portraits: Vec<MangaCharacterPortraitRefSummary>,
    pub available_reference_images: Vec<GeneratedImageRecord>,
    pub workflow_run_id: Option<i64>,
    pub resume_from_checkpoint: bool,
    pub stop_after: Option<a4n_api_contract::manga::MangaPipelineStopAfter>,
    pub run_stage: Option<a4n_domain::manga::MangaPipelineArtifactStage>,
}

fn manga_pipeline_prompts_for_run(
    run_stage: Option<MangaPipelineArtifactStage>,
    stop_after: Option<a4n_api_contract::manga::MangaPipelineStopAfter>,
) -> Vec<&'static str> {
    use a4n_api_contract::manga::MangaPipelineStopAfter as StopAfter;
    if is_manga_visual_design_range(run_stage, stop_after) {
        return vec![
            "manga_page_adaptation_plan",
            "manga_page_storyboard",
            "manga_page_reference_discovery",
        ];
    }
    if let Some(stage) = run_stage {
        return match stage {
            MangaPipelineArtifactStage::Preprocessing => {
                a4n_domain::manga::MangaPreprocessingStep::ALL
                    .into_iter()
                    .map(|step| step.prompt_name())
                    .collect()
            }
            MangaPipelineArtifactStage::PageSlots => {
                vec!["manga_page_outline", "manga_page_content"]
            }
            MangaPipelineArtifactStage::PageAdaptation => {
                vec!["manga_page_adaptation_plan"]
            }
            MangaPipelineArtifactStage::Storyboard => vec!["manga_page_storyboard"],
            MangaPipelineArtifactStage::ReferenceDiscovery => {
                vec!["manga_page_reference_discovery"]
            }
            MangaPipelineArtifactStage::DrawingPrompt => vec!["manga_page_drawing_prompt"],
            MangaPipelineArtifactStage::Image
            | MangaPipelineArtifactStage::PageContent
            | MangaPipelineArtifactStage::ReferenceBindings => Vec::new(),
        };
    }

    let mut prompt_names = vec!["manga_page_outline", "manga_page_content"];
    if stop_after == Some(StopAfter::PageSlots) {
        return prompt_names;
    }
    prompt_names.push("manga_page_adaptation_plan");
    if stop_after == Some(StopAfter::PageAdaptation) {
        return prompt_names;
    }
    prompt_names.push("manga_page_storyboard");
    if stop_after == Some(StopAfter::Storyboard) {
        return prompt_names;
    }
    prompt_names.push("manga_page_reference_discovery");
    if stop_after == Some(StopAfter::ReferenceDiscovery) {
        return prompt_names;
    }
    prompt_names.push("manga_page_drawing_prompt");
    prompt_names
}

fn validate_manga_run_stage_scope(
    run_stage: Option<MangaPipelineArtifactStage>,
    page_number: Option<u32>,
) -> Result<(), AppError> {
    let Some(stage) = run_stage else {
        return Ok(());
    };
    if stage.page_scoped() != page_number.is_some() {
        return Err(AppError::InvalidArgument(if stage.page_scoped() {
            "页级漫画步骤必须指定页码".into()
        } else {
            "章节级漫画步骤不能指定页码".into()
        }));
    }
    match stage {
        MangaPipelineArtifactStage::PageContent => Err(AppError::InvalidArgument(
            "页面内容通过分页产物编辑，不单独生成".into(),
        )),
        MangaPipelineArtifactStage::ReferenceBindings => Err(AppError::InvalidArgument(
            "参考图绑定通过参考图面板管理".into(),
        )),
        _ => Ok(()),
    }
}

fn validate_manga_run_scope(
    run_stage: Option<MangaPipelineArtifactStage>,
    stop_after: Option<a4n_api_contract::manga::MangaPipelineStopAfter>,
    page_number: Option<u32>,
) -> Result<(), AppError> {
    if is_manga_visual_design_range(run_stage, stop_after) {
        Ok(())
    } else {
        validate_manga_run_stage_scope(run_stage, page_number)
    }
}

impl WorkerState {
    pub(crate) async fn begin_pipeline_workflow(
        &self,
        request: a4n_worker_contract::WorkerEnvelope<MangaPipelineWorkflowInput>,
    ) -> Result<i64, WorkerFailure> {
        crate::protocol::validate_request(&request, MANGA_PIPELINE_BEGIN_WORKFLOW_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        let project_id = request.require_project_scope(request.payload.project_id)?;
        WorkerFailure::require_positive_id(request.payload.chapter_id, "chapter_id")?;
        if request.payload.task_id.trim().is_empty() {
            return Err(WorkerFailure::invalid_request("task_id 不能为空"));
        }
        verify_manga_access(
            self.database.executor(),
            project_id,
            user_id,
            ProjectAccessRole::Editor,
        )
        .await?;
        let input = request.payload;
        if !input.resume_from_checkpoint
            && let Some(stage) = input.run_stage
            && stage != MangaPipelineArtifactStage::ReferenceBindings
        {
            self.check_new_stage(project_id, input.chapter_id, stage, input.page_number)
                .await?;
        }
        a4n_db::manga::begin_manga_pipeline_workflow(
            self.database.executor(),
            user_id,
            project_id,
            input.chapter_id,
            input.source_fingerprint,
            &input.task_id,
            input.resume_from_checkpoint,
        )
        .await
        .map_err(a4n_worker_db_adapter::map_app_error)
    }

    pub(super) async fn inspect(
        &self,
        user_id: i64,
        input: MangaPipelineInspection,
        host: &MangaHost,
    ) -> Result<MangaPipelineResult, WorkerFailure> {
        verify_manga_access(
            self.database.executor(),
            input.project_id,
            user_id,
            ProjectAccessRole::Editor,
        )
        .await?;
        match input.kind {
            MangaInspectionKind::Preflight => self
                .preflight_manga_pipeline_validated(
                    input.project_id,
                    input.chapter_number,
                    input.page_number,
                    input.stop_after,
                    input.run_stage,
                    host,
                )
                .await
                .map(|()| MangaPipelineResult::PreflightAccepted),
            MangaInspectionKind::Preview {
                resume_from_checkpoint,
            } => self
                .prepare_manga_pipeline_preview_validated(input, resume_from_checkpoint, host)
                .await
                .map(MangaPipelineResult::Preview),
        }
        .map_err(a4n_worker_db_adapter::map_app_error)
    }

    pub async fn preflight_manga_pipeline_validated(
        &self,
        project_id: i64,
        chapter_number: i32,
        page_number: Option<u32>,
        stop_after: Option<a4n_api_contract::manga::MangaPipelineStopAfter>,
        run_stage: Option<MangaPipelineArtifactStage>,
        host: &MangaHost,
    ) -> Result<(), AppError> {
        validate_manga_page_scope(page_number, stop_after)?;
        validate_manga_run_scope(run_stage, stop_after, page_number)?;
        let prompt_names = manga_pipeline_prompts_for_run(run_stage, stop_after);
        let db = self.database.executor();
        let source =
            a4n_db::project::chapter_manga_source_by_number(db, project_id, chapter_number, true)
                .await?;
        a4n_manga_core::validate_manga_source_write(
            &source.status,
            source.chapter_number,
            "启动漫画流水线",
        )
        .map_err(AppError::InvalidArgument)?;
        if run_stage == Some(MangaPipelineArtifactStage::Preprocessing) {
            for prompt_name in prompt_names {
                host.validate_prompt(prompt_name, false).await?;
            }
            return Ok(());
        }
        let preprocessing = a4n_db::manga::manga_pipeline_artifact(
            db,
            project_id,
            source.chapter_id,
            MangaPipelineArtifactStage::Preprocessing,
            None,
        )
        .await?
        .ok_or_else(|| AppError::InvalidState {
            current: "manga_preprocessing_missing".into(),
            operation: "请先完成漫画预处理".into(),
        })?;
        let preprocessing_input_fingerprint =
            a4n_db::manga::current_manga_preprocessing_input_fingerprint(
                db,
                project_id,
                &a4n_domain::source_text_hash(&source.content),
                source.chapter_number,
            )
            .await?;
        if preprocessing.stale || preprocessing.input_fingerprint != preprocessing_input_fingerprint
        {
            return Err(AppError::InvalidState {
                current: "manga_preprocessing_stale".into(),
                operation: "原文章节已变化，请重新运行漫画预处理".into(),
            });
        }
        let adaptation_source = a4n_db::project::resolve_chapter_source(
            self.database.executor(),
            project_id,
            source.chapter_id,
        )
        .await
        .map_err(resolve_manga_source_error)?;
        require_adopted_manga_adaptation(db, &adaptation_source, &preprocessing.output_fingerprint)
            .await?;
        let requested_page_number = page_number
            .map(|page_number| {
                i32::try_from(page_number)
                    .map_err(|_| AppError::InvalidArgument("漫画页码超出 i32 范围".into()))
            })
            .transpose()?;
        if let Some(page_number) = requested_page_number {
            if a4n_db::manga::manga_page_prompt_for_image_generation(
                db,
                project_id,
                source.chapter_id,
                page_number,
            )
            .await?
            .is_none()
            {
                return Err(AppError::InvalidArgument(format!(
                    "漫画第 {page_number} 页不存在，无法启动单页流水线"
                )));
            }
        }
        for prompt_name in prompt_names {
            host.validate_prompt(prompt_name, true).await?;
        }
        Ok(())
    }

    pub async fn prepare_manga_pipeline_preview_validated(
        &self,
        input: MangaPipelineInspection,
        resume_from_checkpoint: bool,
        host: &MangaHost,
    ) -> Result<Vec<MangaPipelinePreviewStep>, AppError> {
        if is_manga_visual_design_range(input.run_stage, input.stop_after) {
            return Err(AppError::InvalidArgument(
                "分镜与参考图组合运行不支持请求预览".into(),
            ));
        }
        validate_manga_page_scope(input.page_number, input.stop_after)?;
        validate_manga_run_scope(input.run_stage, input.stop_after, input.page_number)?;
        let db = self.database.executor();
        let source = a4n_db::project::chapter_manga_source_by_number(
            db,
            input.project_id,
            input.chapter_number,
            true,
        )
        .await?;
        a4n_manga_core::validate_manga_source_write(
            &source.status,
            source.chapter_number,
            "预览漫画流水线提示词",
        )
        .map_err(AppError::InvalidArgument)?;
        let (character_portraits, available_reference_images) =
            admission::manga_pipeline_references(db, input.project_id, source.chapter_id).await?;
        let workflow_fingerprint = a4n_manga_core::manga_pipeline_run_fingerprint(
            &source.content,
            &character_portraits,
            &available_reference_images,
            input.run_stage,
        );
        let workflow_run_id = if resume_from_checkpoint {
            Some(
                a4n_db::manga::resumable_manga_workflow(
                    db,
                    input.project_id,
                    source.chapter_id,
                    &workflow_fingerprint,
                )
                .await?
                .id,
            )
        } else {
            None
        };
        self.preview_generate_page_prompt_requests(MangaPipelineRequestPreviewInput {
            chapter_id: source.chapter_id,
            project_id: input.project_id,
            page_number: input.page_number,
            host,
            character_portraits,
            available_reference_images,
            workflow_run_id,
            resume_from_checkpoint: workflow_run_id.is_some(),
            stop_after: input.stop_after,
            run_stage: input.run_stage,
        })
        .await
    }
}

#[cfg(test)]
mod preflight_tests {
    use super::{manga_pipeline_prompts_for_run, validate_manga_run_stage_scope};
    use a4n_api_contract::manga::MangaPipelineStopAfter;
    use a4n_domain::manga::MangaPipelineArtifactStage;

    #[test]
    fn preflight_only_renders_prompts_used_by_the_requested_stages() {
        assert_eq!(
            manga_pipeline_prompts_for_run(
                Some(MangaPipelineArtifactStage::Image),
                Some(MangaPipelineStopAfter::Image),
            ),
            Vec::<&str>::new(),
        );
        assert_eq!(
            manga_pipeline_prompts_for_run(
                Some(MangaPipelineArtifactStage::ReferenceDiscovery),
                Some(MangaPipelineStopAfter::ReferenceDiscovery),
            ),
            ["manga_page_reference_discovery"],
        );
        assert_eq!(
            manga_pipeline_prompts_for_run(None, Some(MangaPipelineStopAfter::PageAdaptation),),
            [
                "manga_page_outline",
                "manga_page_content",
                "manga_page_adaptation_plan"
            ],
        );
        assert_eq!(
            manga_pipeline_prompts_for_run(None, Some(MangaPipelineStopAfter::Storyboard),),
            [
                "manga_page_outline",
                "manga_page_content",
                "manga_page_adaptation_plan",
                "manga_page_storyboard",
            ],
        );
    }

    #[test]
    fn manual_artifact_stages_cannot_be_started_as_generation_runs() {
        assert!(
            validate_manga_run_stage_scope(Some(MangaPipelineArtifactStage::PageContent), Some(1),)
                .is_err()
        );
        assert!(
            validate_manga_run_stage_scope(
                Some(MangaPipelineArtifactStage::ReferenceBindings),
                Some(1),
            )
            .is_err()
        );
        assert!(
            validate_manga_run_stage_scope(Some(MangaPipelineArtifactStage::Image), Some(1),)
                .is_ok()
        );
    }
}
fn resolve_manga_source_error(error: a4n_db::project::ResolveChapterSourceError) -> AppError {
    use a4n_db::project::ResolveChapterSourceError::*;
    match error {
        InvalidArgument(message) => AppError::InvalidArgument(message),
        InvalidState(current) => AppError::InvalidState {
            current,
            operation: "解析漫画章节来源".into(),
        },
        NotFound(message) => AppError::NotFound(message),
        Database(error) => AppError::database(error),
    }
}

async fn require_adopted_manga_adaptation(
    db: &impl a4n_db::DbExecutor,
    source: &a4n_domain::chapter::ResolvedChapterSource,
    preprocessing_fingerprint: &str,
) -> Result<a4n_domain::media_authoring::PreparedAdaptation, AppError> {
    use a4n_domain::media_authoring::{AdaptationTarget, require_manga_adaptation};
    require_manga_adaptation(
        a4n_db::media_authoring::current_adaptation(db, source, AdaptationTarget::Manga).await?,
        preprocessing_fingerprint,
    )
}
