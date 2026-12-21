use a4n_db::{
    DatabaseTransaction, DbExecutor, TransactionTrait, manga, project::ChapterMangaSourceSummary,
};
use a4n_domain::{
    collaboration::ProjectAccessRole,
    manga::{
        MangaPageContentV1, MangaPageDrawingPromptV2, MangaPageGenerationLayoutV4,
        MangaPagePromptRecord, MangaPageReferenceDiscoveryV1, MangaPipelineArtifactDraft,
        MangaPipelineArtifactRecord, MangaPipelineArtifactStage as Stage, MangaPreprocessingV3,
    },
    project::required_text,
    source_text_hash,
};
use a4n_error::AppError;
use a4n_manga_core::pipeline::{parse_manga_page_slots, resolve_manga_page_slots};
use a4n_manga_record_worker_contract::{
    MANGA_ARTIFACT_SAVE_OPERATION, MANGA_PROMPT_UPDATE_OPERATION, MangaPagePromptSummary,
    SaveMangaPipelineArtifactInput, UpdateMangaPromptInput,
};
use a4n_worker_contract::WorkerEnvelope;
use a4n_worker_db_adapter::{map_app_error, map_database_error};
use chrono::Utc;
use serde_json::{Value, json};

use super::{
    WorkerState,
    access::{verify_manga_access, writable_manga_source},
    protocol::{WorkerFailure, manga_error, validate_request},
    records::{prompt_summary, required_prompt},
};

mod page_slots;
use page_slots::sync_page_slots_page_projections;

impl WorkerState {
    pub(super) async fn save_artifact(
        &self,
        request: WorkerEnvelope<SaveMangaPipelineArtifactInput>,
    ) -> Result<MangaPipelineArtifactRecord, WorkerFailure> {
        validate_request(&request, MANGA_ARTIFACT_SAVE_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        request.require_project_scope(request.payload.project_id)?;
        let input = request.payload;
        let db = self.database.executor();
        verify_manga_access(db, input.project_id, user_id, ProjectAccessRole::Editor).await?;
        let tx = db.begin().await.map_err(map_database_error)?;
        manga::lock_manual_manga_artifact_write(&tx, input.project_id, input.chapter_id)
            .await
            .map_err(manga_error)?;
        let source =
            writable_manga_source(&tx, input.project_id, input.chapter_id, "编辑漫画阶段产物")
                .await?;
        let record = save_artifact(&tx, input, &source)
            .await
            .map_err(map_app_error)?;
        tx.commit().await.map_err(map_database_error)?;
        Ok(record)
    }

    pub(super) async fn update_prompt(
        &self,
        request: WorkerEnvelope<UpdateMangaPromptInput>,
    ) -> Result<MangaPagePromptSummary, WorkerFailure> {
        validate_request(&request, MANGA_PROMPT_UPDATE_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        let input = request.payload;
        let image_prompt = required_text(&input.image_prompt, "整页漫画提示词")
            .map_err(WorkerFailure::invalid_request)?;
        let (tx, prompt, source) = self
            .begin_page_artifact_edit(
                user_id,
                request.project_id,
                input.prompt_id,
                &input.expected_updated_at,
                "修改整页漫画提示词",
            )
            .await?;
        let prompt = if prompt.image_prompt.trim() == image_prompt {
            prompt
        } else {
            write_drawing_prompt(
                &tx,
                &prompt,
                image_prompt,
                input.expected_updated_at,
                &source,
            )
            .await?
        };
        let summary = prompt_summary(&tx, &prompt).await?;
        tx.commit().await.map_err(map_database_error)?;
        Ok(summary)
    }

    pub(super) async fn begin_page_artifact_edit(
        &self,
        user_id: i64,
        project_scope: Option<i64>,
        prompt_id: i64,
        expected_updated_at: &str,
        operation: &str,
    ) -> Result<
        (
            DatabaseTransaction,
            MangaPagePromptRecord,
            ChapterMangaSourceSummary,
        ),
        WorkerFailure,
    > {
        let db = self.database.executor();
        let prompt = required_prompt(db, prompt_id, project_scope).await?;
        let (project_id, chapter_id) = (prompt.project_id, prompt.chapter_id);
        verify_manga_access(db, project_id, user_id, ProjectAccessRole::Editor).await?;
        let tx = db.begin().await.map_err(map_database_error)?;
        manga::lock_manual_manga_artifact_write(&tx, project_id, chapter_id)
            .await
            .map_err(manga_error)?;
        let prompt = required_prompt(&tx, prompt_id, Some(project_id)).await?;
        if prompt.chapter_id != chapter_id
            || expected_updated_at.trim() != prompt.updated_at.to_string()
        {
            return Err(WorkerFailure::invalid_request(
                "漫画提示词已被其他操作修改，请刷新后重试",
            ));
        }
        let source = writable_manga_source(&tx, project_id, chapter_id, operation).await?;
        Ok((tx, prompt, source))
    }
}

pub(super) async fn write_drawing_prompt(
    db: &DatabaseTransaction,
    prompt: &MangaPagePromptRecord,
    image_prompt: &str,
    expected_updated_at: String,
    source: &ChapterMangaSourceSummary,
) -> Result<MangaPagePromptRecord, WorkerFailure> {
    let artifact = SaveMangaPipelineArtifactInput::drawing_prompt(
        prompt,
        image_prompt.to_owned(),
        expected_updated_at,
    )
    .map_err(map_app_error)?;
    save_artifact(db, artifact, source)
        .await
        .map_err(map_app_error)?;
    required_prompt(db, prompt.id, Some(prompt.project_id)).await
}

pub(super) async fn save_artifact(
    db: &(impl DbExecutor + a4n_db::DbTransactionExecutor),
    input: SaveMangaPipelineArtifactInput,
    source: &ChapterMangaSourceSummary,
) -> Result<MangaPipelineArtifactRecord, AppError> {
    let SaveMangaPipelineArtifactInput {
        project_id,
        chapter_id,
        stage,
        page_number,
        expected_prompt_updated_at,
        payload,
    } = input;
    match (stage.page_scoped(), page_number) {
        (true, Some(page)) if page > 0 => {}
        (true, _) => {
            return Err(AppError::InvalidArgument(
                "页级漫画阶段必须指定正整数页码".into(),
            ));
        }
        (false, None) => {}
        (false, Some(_)) => {
            return Err(AppError::InvalidArgument(
                "章节级漫画阶段不能指定页码".into(),
            ));
        }
    }
    let before =
        manga::manga_pipeline_artifact(db, project_id, chapter_id, stage, page_number).await?;
    let content_sha256 = source_text_hash(&source.content);
    let now = Utc::now().naive_utc();
    let mut slots_to_project = None;
    let (input_fingerprint, stale, projection) = match stage {
        Stage::Preprocessing => {
            let preprocessing: MangaPreprocessingV3 = parse_payload(&payload)?;
            preprocessing
                .validate()
                .map_err(AppError::InvalidArgument)?;
            let fingerprint = manga::current_manga_preprocessing_input_fingerprint(
                db,
                project_id,
                &content_sha256,
                source.chapter_number,
            )
            .await?;
            (fingerprint, false, None)
        }
        Stage::PageSlots => {
            let (source, adaptation, spans) =
                manga::current_manga_page_source(db, project_id, chapter_id).await?;
            let slots = parse_manga_page_slots(&payload, &adaptation, &spans, "manga_page_slots")?;
            let unchanged = before
                .as_ref()
                .filter(|record| !record.stale && record.payload == payload);
            let fingerprint = if let Some(record) = unchanged {
                record.input_fingerprint.clone()
            } else {
                source_text_hash(
                    &json!({
                        "contract": "manga_page_slots_manual_v1",
                        "source_content_sha256": content_sha256,
                        "adaptation_plan": adaptation.record.reference(),
                        "payload": payload,
                    })
                    .to_string(),
                )
            };
            slots_to_project = Some((source, adaptation, slots, unchanged.is_none()));
            (fingerprint, false, None)
        }
        Stage::ReferenceBindings | Stage::Image => {
            return Err(AppError::InvalidArgument(
                "该阶段需通过专用操作修改产物".into(),
            ));
        }
        _ => {
            let page = page_number.expect("page scope validated");
            let page_number = i32::try_from(page)
                .map_err(|_| AppError::InvalidArgument("漫画页码超出范围".into()))?;
            let prompt = manga::manga_page_prompt_for_image_generation(
                db,
                project_id,
                chapter_id,
                page_number,
            )
            .await?
            .ok_or_else(|| AppError::NotFound("漫画页面不存在".into()))?;
            let mut layout = a4n_manga_core::manga_page_pipeline_layout(
                prompt.id,
                prompt.page_number,
                prompt.layout.as_ref(),
            )
            .map_err(AppError::InvalidArgument)?;
            let expected_updated_at = expected_prompt_updated_at
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    AppError::InvalidArgument(
                        "保存页面阶段产物必须提供页面提示词版本，请刷新后重试".into(),
                    )
                })?;
            apply_page_payload(db, &prompt, &mut layout, stage, page, &payload).await?;
            let fingerprint = before.as_ref().map_or_else(
                || source_text_hash(&format!("manual:{content_sha256}:{}:{page}", stage.key())),
                |record| record.input_fingerprint.clone(),
            );
            layout
                .pipeline
                .stage_fingerprints
                .insert(stage.fingerprint_key().into(), fingerprint.clone());
            let projection = manga::MangaPipelineArtifactProjectionUpdate {
                page_prompt: prompt,
                layout: serde_json::to_value(layout)?,
                expected_updated_at: expected_updated_at.to_owned(),
            };
            (
                fingerprint,
                before.is_some_and(|record| record.stale),
                Some(projection),
            )
        }
    };
    let record = manga::save_manga_pipeline_artifact_with_projection(
        db,
        MangaPipelineArtifactDraft {
            project_id,
            chapter_id,
            stage,
            page_number,
            input_fingerprint,
            payload,
            stale,
        },
        projection,
        now,
    )
    .await?;
    if let Some((source, adaptation, slots, changed)) = slots_to_project {
        sync_page_slots_page_projections(db, &source, &adaptation, slots, &record, changed, now)
            .await?;
    }
    Ok(record)
}

async fn apply_page_payload(
    db: &impl DbExecutor,
    prompt: &MangaPagePromptRecord,
    layout: &mut MangaPageGenerationLayoutV4,
    stage: Stage,
    page_number: u32,
    payload: &Value,
) -> Result<(), AppError> {
    let (project_id, chapter_id) = (prompt.project_id, prompt.chapter_id);
    let stage_payload =
        |stage| manga::required_page_stage_payload(db, project_id, chapter_id, stage, page_number);
    match stage {
        Stage::PageContent => {
            let content: MangaPageContentV1 = parse_payload(payload)?;
            validate_page_content(db, project_id, chapter_id, page_number, &content).await?;
            layout.pipeline.page_content = Some(content);
        }
        Stage::PageAdaptation => {
            let content = serde_json::from_value(stage_payload(Stage::PageContent).await?)?;
            layout.pipeline.page_adaptation = Some(manga::parse_manga_page_adaptation(
                payload,
                &content,
                "manga_page_adaptation_plan",
            )?);
        }
        Stage::Storyboard => {
            let content = serde_json::from_value(stage_payload(Stage::PageContent).await?)?;
            let adaptation = manga::parse_manga_page_adaptation(
                &stage_payload(Stage::PageAdaptation).await?,
                &content,
                "manga_page_adaptation_plan",
            )?;
            layout.pipeline.storyboard = Some(manga::parse_manga_page_storyboard(
                payload,
                page_number,
                &content,
                &adaptation,
                "manga_page_storyboard",
            )?);
        }
        Stage::ReferenceDiscovery | Stage::DrawingPrompt => {
            manga::validate_page_artifact_chain_to_storyboard(
                db,
                project_id,
                chapter_id,
                page_number,
            )
            .await?;
            let discovery: MangaPageReferenceDiscoveryV1 = if stage == Stage::ReferenceDiscovery {
                parse_payload(payload)?
            } else {
                serde_json::from_value(stage_payload(Stage::ReferenceDiscovery).await?)?
            };
            validate_reference_discovery(db, prompt, &discovery).await?;
            if stage == Stage::ReferenceDiscovery {
                layout.pipeline.reference_discovery = Some(discovery);
            } else {
                let drawing: MangaPageDrawingPromptV2 = parse_payload(payload)?;
                if drawing.page_number != page_number || drawing.image_prompt.trim().is_empty() {
                    return Err(AppError::InvalidArgument(
                        "绘图提示词页码无效或内容为空".into(),
                    ));
                }
                layout.pipeline.drawing_prompt = Some(drawing);
            }
        }
        _ => return Err(AppError::InvalidArgument("当前阶段没有页面布局投影".into())),
    }
    Ok(())
}

async fn validate_reference_discovery(
    db: &impl DbExecutor,
    prompt: &MangaPagePromptRecord,
    discovery: &MangaPageReferenceDiscoveryV1,
) -> Result<(), AppError> {
    let (project_id, root_id) =
        a4n_db::project::project_or_derived_family_access_ids(db, prompt.project_id).await?;
    let project_ids = std::iter::once(project_id)
        .chain(root_id)
        .collect::<Vec<_>>();
    let images = a4n_db::video::read_models::video_reference_candidate_image_records(
        db,
        &project_ids,
        prompt.chapter_id,
    )
    .await?;
    a4n_manga_core::validate_saved_manga_page_reference_discovery(
        discovery,
        &images,
        prompt.generated_image_id,
    )
    .map_err(AppError::InvalidArgument)
}

async fn validate_page_content(
    db: &impl DbExecutor,
    project_id: i64,
    chapter_id: i64,
    page_number: u32,
    content: &MangaPageContentV1,
) -> Result<(), AppError> {
    content.validate().map_err(AppError::InvalidArgument)?;
    let (_, adaptation, spans) =
        manga::current_manga_page_source(db, project_id, chapter_id).await?;
    let page_slots =
        manga::manga_pipeline_artifact(db, project_id, chapter_id, Stage::PageSlots, None)
            .await?
            .ok_or_else(|| AppError::InvalidState {
                current: "manga_page_slots_missing".into(),
                operation: "请先完成分页".into(),
            })?;
    if page_slots.stale {
        return Err(AppError::InvalidState {
            current: "manga_page_slots_stale".into(),
            operation: "请先重新运行分页".into(),
        });
    }
    let mut slots =
        parse_manga_page_slots(&page_slots.payload, &adaptation, &spans, "manga_page_slots")?;
    let slot = slots
        .pages
        .iter_mut()
        .find(|slot| slot.page_number == page_number)
        .ok_or_else(|| AppError::InvalidArgument("页面内容不属于当前分页计划".into()))?;
    slot.content = content.clone();
    let mut artifacts =
        manga::manga_pipeline_artifacts_by_chapter(db, project_id, chapter_id).await?;
    artifacts.retain(|artifact| {
        artifact.stage != Stage::PageContent || artifact.page_number != Some(page_number)
    });
    resolve_manga_page_slots(slots, &artifacts, &adaptation, &spans).map(|_| ())
}

fn parse_payload<T: serde::de::DeserializeOwned>(payload: &Value) -> Result<T, AppError> {
    serde_json::from_value(payload.clone())
        .map_err(|error| AppError::InvalidArgument(error.to_string()))
}
