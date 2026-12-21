use std::collections::HashMap;

use crate::pipeline_session::callback_app_error;
use a4n_db::{DbExecutor, DbTransactionExecutor, TransactionTrait, manga};
use a4n_domain::{
    collaboration::ProjectAccessRole,
    manga::{
        MANGA_PAGE_SLOT_LIMIT, MangaPageGenerationLayoutV4, MangaPagePromptRecord,
        MangaPagePromptSyncDraft, MangaPageSlotsV1, MangaPipelineArtifactDraft,
        MangaPipelineArtifactStage,
    },
    source_text_hash,
};
use a4n_error::AppError;
use a4n_manga_core::pipeline::validate_manga_page_slots;
use a4n_manga_record_worker_contract::PublishMangaPageImageInput;
use chrono::{NaiveDateTime, Utc};
use serde_json::Value;

use super::{WorkerState, access::verify_manga_access};

pub(super) struct GeneratedMangaPageSlots {
    pub slots: MangaPageSlotsV1,
    pub input_fingerprint: String,
}

pub(super) struct GeneratedMangaPage {
    pub draft: MangaPagePromptSyncDraft,
    pub expected_updated_at: Option<NaiveDateTime>,
    pub new_stage: Option<MangaPipelineArtifactStage>,
}

pub(super) struct CommitMangaPagesInput<'a> {
    pub project_id: i64,
    pub chapter_id: i64,
    pub workflow_run_id: i64,
    pub task_id: &'a str,
    pub page_slots: Option<GeneratedMangaPageSlots>,
    pub pages: Vec<GeneratedMangaPage>,
    pub image: Option<PublishMangaPageImageInput>,
}

impl WorkerState {
    pub(super) async fn commit_pages(
        &self,
        user_id: i64,
        mut input: CommitMangaPagesInput<'_>,
    ) -> Result<Vec<MangaPagePromptRecord>, AppError> {
        let (project_id, chapter_id) = (input.project_id, input.chapter_id);
        if !(1..=MANGA_PAGE_SLOT_LIMIT).contains(&input.pages.len()) || chapter_id <= 0 {
            return Err(AppError::InvalidArgument(format!(
                "保存漫画生成页面需要有效章节和 1–{MANGA_PAGE_SLOT_LIMIT} 个页面"
            )));
        }
        let tx = self.database.executor().begin().await?;
        verify_manga_access(&tx, project_id, user_id, ProjectAccessRole::Editor)
            .await
            .map_err(|error| callback_app_error(error.into()))?;
        manga::lock_generated_manga_artifact_write(
            &tx,
            project_id,
            chapter_id,
            input.workflow_run_id,
            input.task_id,
        )
        .await?;
        if let Some(image) = input.image.take() {
            let [page] = input.pages.as_mut_slice() else {
                return Err(AppError::InvalidArgument("成图发布必须对应单页".into()));
            };
            match manga::publish_manga_page_image_in_transaction(
                &tx,
                (project_id, chapter_id, page.draft.page_number),
                image.page_prompt_id,
                image.image_id,
                image.expected_prompt_updated_at,
                Utc::now().naive_utc(),
            )
            .await?
            {
                manga::MangaPageImagePublication::Bound(updated_at) => {
                    page.expected_updated_at = Some(updated_at);
                }
                manga::MangaPageImagePublication::AlreadyBound => {}
                manga::MangaPageImagePublication::Rejected(error) => {
                    tx.commit().await?;
                    return Err(error.into());
                }
            }
        }
        let rows = commit_pages(&tx, input).await?;
        tx.commit().await?;
        Ok(rows)
    }
}

async fn commit_pages(
    db: &(impl DbExecutor + DbTransactionExecutor),
    input: CommitMangaPagesInput<'_>,
) -> Result<Vec<MangaPagePromptRecord>, AppError> {
    let CommitMangaPagesInput {
        project_id,
        chapter_id,
        page_slots,
        pages,
        ..
    } = input;
    let page_numbers = pages
        .iter()
        .map(|page| page.draft.page_number)
        .collect::<Vec<_>>();
    let existing = manga::manga_page_prompts_for_update(db, project_id, chapter_id, &page_numbers)
        .await?
        .into_iter()
        .map(|row| (row.page_number, row))
        .collect::<HashMap<_, _>>();
    let now = Utc::now().naive_utc();
    let mut drafts = Vec::with_capacity(pages.len());
    let mut deltas = Vec::with_capacity(pages.len());
    for page in pages {
        let previous = existing.get(&page.draft.page_number);
        if previous.map(|row| row.updated_at) != page.expected_updated_at {
            return Err(AppError::InvalidState {
                current: "manga_page_prompt_changed".into(),
                operation: format!("第 {} 页提示词已变更，请刷新后重试", page.draft.page_number),
            });
        }
        let layout = page
            .draft
            .layout
            .as_ref()
            .ok_or_else(|| AppError::InvalidArgument("漫画页面缺少布局".into()))?;
        let layout: MangaPageGenerationLayoutV4 = serde_json::from_value(layout.clone())?;
        deltas.push((
            previous.and_then(|row| row.layout.as_ref()),
            layout,
            page.new_stage,
        ));
        drafts.push(page.draft);
    }
    if let Some(new) = page_slots {
        let (source, adaptation, spans) =
            manga::current_manga_page_source(db, project_id, chapter_id).await?;
        validate_manga_page_slots(&new.slots, &adaptation, &spans, "manga_page_slots")?;
        let authoring_source = a4n_domain::media_authoring::authoring_source(&source)?;
        let adaptation_ref = adaptation.record.reference();
        if new.slots.pages.len() != deltas.len()
            || !new
                .slots
                .pages
                .iter()
                .zip(&deltas)
                .all(|(slot, (_, layout, _))| {
                    slot.page_number == layout.page_number
                        && layout.pipeline.page_content.as_ref() == Some(&slot.content)
                        && layout
                            .source
                            .matches_authoring(&authoring_source, &adaptation_ref)
                })
        {
            return Err(AppError::InvalidArgument(
                "生成的分页与页面内容投影不一致".into(),
            ));
        }
        manga::create_manga_pipeline_artifact(
            db,
            MangaPipelineArtifactDraft {
                project_id,
                chapter_id,
                stage: MangaPipelineArtifactStage::PageSlots,
                page_number: None,
                input_fingerprint: new.input_fingerprint,
                payload: serde_json::to_value(new.slots)?,
                stale: false,
            },
            now,
        )
        .await?;
    }
    let rows =
        manga::sync_manga_page_prompts_by_chapter(db, project_id, chapter_id, drafts, now).await?;
    for (before, after, new_stage) in deltas {
        persist_page_pipeline_artifact_delta(db, project_id, chapter_id, before, after, new_stage)
            .await?;
    }
    Ok(rows)
}

async fn persist_page_pipeline_artifact_delta(
    db: &impl DbExecutor,
    project_id: i64,
    chapter_id: i64,
    old_layout: Option<&Value>,
    new: MangaPageGenerationLayoutV4,
    force_stage: Option<MangaPipelineArtifactStage>,
) -> Result<(), AppError> {
    let page_number = new.page_number;
    let legacy_v3 = old_layout
        .and_then(|layout| layout.get("schema_version"))
        .and_then(Value::as_str)
        == Some("manga_page_generation_v3");
    let old = match old_layout {
        Some(layout) if legacy_v3 => Some(
            a4n_manga_core::manga_page_pipeline_layout_from_value(page_number, layout)
                .map_err(AppError::InvalidArgument)?,
        ),
        Some(layout) => Some(serde_json::from_value::<MangaPageGenerationLayoutV4>(
            layout.clone(),
        )?),
        None => None,
    };
    let page = Some(page_number);
    let old_pipeline = old.as_ref().map(|layout| &layout.pipeline);
    let new_pipeline = &new.pipeline;
    let old_storyboard_fingerprint = if legacy_v3
        && old_pipeline.and_then(|pipeline| pipeline.storyboard.as_ref())
            == new_pipeline.storyboard.as_ref()
    {
        new_pipeline.stage_fingerprints.get("storyboard")
    } else {
        old_pipeline.and_then(|pipeline| pipeline.stage_fingerprints.get("storyboard"))
    };
    let old_drawing_prompt_fingerprint = if legacy_v3
        && old_pipeline.and_then(|pipeline| pipeline.drawing_prompt.as_ref())
            == new_pipeline.drawing_prompt.as_ref()
    {
        new_pipeline.stage_fingerprints.get("drawing_prompt")
    } else {
        old_pipeline.and_then(|pipeline| pipeline.stage_fingerprints.get("drawing_prompt"))
    };
    persist_page_stage_artifact_if_changed(
        db,
        project_id,
        chapter_id,
        &new.source.content_sha256,
        page,
        MangaPipelineArtifactStage::PageContent,
        old_pipeline.and_then(|pipeline| pipeline.page_content.as_ref()),
        new_pipeline.page_content.as_ref(),
        old_pipeline.and_then(|pipeline| pipeline.stage_fingerprints.get("content")),
        new_pipeline.stage_fingerprints.get("content"),
        force_stage == Some(MangaPipelineArtifactStage::PageContent),
    )
    .await?;
    persist_page_stage_artifact_if_changed(
        db,
        project_id,
        chapter_id,
        &new.source.content_sha256,
        page,
        MangaPipelineArtifactStage::PageAdaptation,
        old_pipeline.and_then(|pipeline| pipeline.page_adaptation.as_ref()),
        new_pipeline.page_adaptation.as_ref(),
        old_pipeline.and_then(|pipeline| pipeline.stage_fingerprints.get("adaptation")),
        new_pipeline.stage_fingerprints.get("adaptation"),
        force_stage == Some(MangaPipelineArtifactStage::PageAdaptation),
    )
    .await?;
    persist_page_stage_artifact_if_changed(
        db,
        project_id,
        chapter_id,
        &new.source.content_sha256,
        page,
        MangaPipelineArtifactStage::Storyboard,
        old_pipeline.and_then(|pipeline| pipeline.storyboard.as_ref()),
        new_pipeline.storyboard.as_ref(),
        old_storyboard_fingerprint,
        new_pipeline.stage_fingerprints.get("storyboard"),
        force_stage == Some(MangaPipelineArtifactStage::Storyboard),
    )
    .await?;
    persist_page_stage_artifact_if_changed(
        db,
        project_id,
        chapter_id,
        &new.source.content_sha256,
        page,
        MangaPipelineArtifactStage::ReferenceDiscovery,
        old_pipeline.and_then(|pipeline| pipeline.reference_discovery.as_ref()),
        new_pipeline.reference_discovery.as_ref(),
        old_pipeline.and_then(|pipeline| pipeline.stage_fingerprints.get("reference_discovery")),
        new_pipeline.stage_fingerprints.get("reference_discovery"),
        force_stage == Some(MangaPipelineArtifactStage::ReferenceDiscovery),
    )
    .await?;
    persist_page_stage_artifact_if_changed(
        db,
        project_id,
        chapter_id,
        &new.source.content_sha256,
        page,
        MangaPipelineArtifactStage::DrawingPrompt,
        old_pipeline.and_then(|pipeline| pipeline.drawing_prompt.as_ref()),
        new_pipeline.drawing_prompt.as_ref(),
        old_drawing_prompt_fingerprint,
        new_pipeline.stage_fingerprints.get("drawing_prompt"),
        force_stage == Some(MangaPipelineArtifactStage::DrawingPrompt),
    )
    .await?;
    if !legacy_v3 || force_stage == Some(MangaPipelineArtifactStage::Image) {
        persist_page_stage_artifact_if_changed(
            db,
            project_id,
            chapter_id,
            &new.source.content_sha256,
            page,
            MangaPipelineArtifactStage::Image,
            old_pipeline.and_then(|pipeline| pipeline.image.as_ref()),
            new_pipeline.image.as_ref(),
            old_pipeline.and_then(|pipeline| pipeline.stage_fingerprints.get("image")),
            new_pipeline.stage_fingerprints.get("image"),
            force_stage == Some(MangaPipelineArtifactStage::Image),
        )
        .await?;
    }
    let old_bindings = old.as_ref().map(|layout| &layout.reference_bindings);
    persist_page_stage_artifact_if_changed(
        db,
        project_id,
        chapter_id,
        &new.source.content_sha256,
        page,
        MangaPipelineArtifactStage::ReferenceBindings,
        old_bindings,
        (!new.reference_bindings.is_empty()).then_some(&new.reference_bindings),
        None,
        None,
        force_stage == Some(MangaPipelineArtifactStage::ReferenceBindings),
    )
    .await
}

async fn persist_page_stage_artifact_if_changed<T: serde::Serialize + PartialEq>(
    db: &impl DbExecutor,
    project_id: i64,
    chapter_id: i64,
    content_sha256: &str,
    page_number: Option<u32>,
    stage: MangaPipelineArtifactStage,
    old_payload: Option<&T>,
    new_payload: Option<&T>,
    old_input_fingerprint: Option<&String>,
    new_input_fingerprint: Option<&String>,
    force: bool,
) -> Result<(), AppError> {
    let Some(payload) = new_payload else {
        return Ok(());
    };
    let input_fingerprint = new_input_fingerprint.cloned().unwrap_or_else(|| {
        source_text_hash(&format!(
            "manual:{}:{}:{}",
            stage.key(),
            content_sha256,
            page_number.unwrap_or_default()
        ))
    });
    if !force && old_payload == Some(payload) && old_input_fingerprint == Some(&input_fingerprint) {
        return Ok(());
    }
    let draft = MangaPipelineArtifactDraft {
        project_id,
        chapter_id,
        stage,
        page_number,
        input_fingerprint,
        payload: serde_json::to_value(payload)?,
        stale: false,
    };
    if stage == MangaPipelineArtifactStage::ReferenceBindings {
        manga::upsert_manga_pipeline_artifact(db, draft, Utc::now().naive_utc()).await?;
    } else {
        manga::create_manga_pipeline_artifact(db, draft, Utc::now().naive_utc()).await?;
    }
    Ok(())
}
