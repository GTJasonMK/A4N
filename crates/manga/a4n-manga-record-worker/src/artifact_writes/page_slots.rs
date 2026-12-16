use a4n_db::{DbExecutor, manga};
use a4n_domain::{
    chapter::ResolvedChapterSource,
    manga::{
        MangaPageGenerationLayoutV4, MangaPageGenerationSchemaVersion, MangaPagePipelineStage,
        MangaPagePipelineStateV1, MangaPagePipelineStatus, MangaPagePromptRecord,
        MangaPagePromptSourceSummary, MangaPagePromptSyncDraft, MangaPageSlotsV1,
        MangaPipelineArtifactDraft, MangaPipelineArtifactRecord, MangaPipelineArtifactStage,
    },
    media_authoring::PreparedAdaptation,
    source_text_hash,
};
use a4n_error::AppError;
use serde_json::json;

pub(super) async fn sync_page_slots_page_projections(
    db: &impl DbExecutor,
    source: &ResolvedChapterSource,
    adaptation: &PreparedAdaptation,
    slots: MangaPageSlotsV1,
    slots_artifact: &MangaPipelineArtifactRecord,
    page_slots_changed: bool,
    now: chrono::NaiveDateTime,
) -> Result<(), AppError> {
    let (project_id, chapter_id) = (slots_artifact.project_id, slots_artifact.chapter_id);
    let source_metadata = MangaPagePromptSourceSummary {
        root_project_id: source.root_project_id,
        source_chapter_id: source.source_chapter_id,
        source_snapshot_id: source.source_snapshot_id,
        source_snapshot_chapter_id: source.source_snapshot_chapter_id,
        source_revision_key: source.source_revision_key.clone(),
        content_sha256: source.content_sha256.clone(),
        adaptation_plan_id: adaptation.record.id,
        adaptation_plan_revision: adaptation.record.revision,
        adaptation_plan_sha256: adaptation.record.sha256.clone(),
    };
    let existing_rows = manga::manga_page_prompts_by_chapter(db, project_id, chapter_id).await?;
    let mut existing_by_page = existing_rows
        .iter()
        .cloned()
        .map(|row| (row.page_number, row))
        .collect::<std::collections::HashMap<_, _>>();
    let manga_page_pipeline_layout = |prompt: &MangaPagePromptRecord| {
        a4n_manga_core::manga_page_pipeline_layout(
            prompt.id,
            prompt.page_number,
            prompt.layout.as_ref(),
        )
    };
    let template = existing_rows
        .first()
        .map(manga_page_pipeline_layout)
        .transpose()
        .map_err(AppError::InvalidArgument)?;
    let prompt_fingerprint = template
        .as_ref()
        .map_or_else(|| json!({}), |layout| layout.prompt_fingerprint.clone());
    let page_plan_ref = template
        .as_ref()
        .and_then(|layout| layout.page_plan_ref.clone());
    let mut drafts = Vec::with_capacity(slots.pages.len());
    let mut content_artifacts = Vec::with_capacity(slots.pages.len());

    for slot in &slots.pages {
        let page_number = i32::try_from(slot.page_number)
            .map_err(|_| AppError::InvalidArgument("漫画页码超出范围".into()))?;
        let existing = existing_by_page.remove(&page_number);
        let existing_layout = existing
            .as_ref()
            .map(manga_page_pipeline_layout)
            .transpose()
            .map_err(AppError::InvalidArgument)?;
        let projection_changed = existing_layout.as_ref().is_none_or(|layout| {
            layout.pipeline.page_content.as_ref() != Some(&slot.content)
                || layout.source != source_metadata
                || layout.prompt_fingerprint != prompt_fingerprint
                || layout.page_plan_ref != page_plan_ref
        });
        let content_payload = serde_json::to_value(&slot.content)?;
        let previous_content_artifact = manga::manga_pipeline_artifact(
            db,
            project_id,
            chapter_id,
            MangaPipelineArtifactStage::PageContent,
            Some(slot.page_number),
        )
        .await?;
        let content_artifact_changed = previous_content_artifact
            .as_ref()
            .is_none_or(|artifact| artifact.stale || artifact.payload != content_payload);
        let content_input_fingerprint = previous_content_artifact
            .as_ref()
            .filter(|artifact| {
                !page_slots_changed
                    && !projection_changed
                    && !artifact.stale
                    && artifact.payload == content_payload
            })
            .map(|artifact| artifact.input_fingerprint.clone())
            .unwrap_or(source_text_hash(&serde_json::to_string(&json!({
                "contract": "manga_page_content_manual_v1",
                "page_slots_output_fingerprint": slots_artifact.output_fingerprint,
                "source_content_sha256": source.content_sha256,
                "page_number": slot.page_number,
                "content": slot.content,
            }))?));
        let mut layout = if let Some(mut layout) = existing_layout {
            layout.source = source_metadata.clone();
            layout.pipeline.source_fingerprint = source.content_sha256.clone();
            layout
        } else {
            let page_id = format!("page-{:04}", slot.page_number);
            MangaPageGenerationLayoutV4 {
                schema_version: MangaPageGenerationSchemaVersion::V4,
                page_id: page_id.clone(),
                page_number: slot.page_number,
                page_plan_ref: page_plan_ref.clone(),
                pipeline: MangaPagePipelineStateV1 {
                    schema_version: a4n_domain::manga::MANGA_PAGE_PIPELINE_STATE_V1.into(),
                    page_id,
                    status: MangaPagePipelineStatus::Pending,
                    stage: MangaPagePipelineStage::Adaptation,
                    attempt: 1,
                    source_fingerprint: source.content_sha256.clone(),
                    stage_fingerprints: Default::default(),
                    page_content: None,
                    page_adaptation: None,
                    storyboard: None,
                    reference_discovery: None,
                    drawing_prompt: None,
                    image: None,
                    error: None,
                },
                reference_bindings: Vec::new(),
                prompt_fingerprint: prompt_fingerprint.clone(),
                source: source_metadata.clone(),
            }
        };
        layout.prompt_fingerprint = prompt_fingerprint.clone();
        layout.page_plan_ref = page_plan_ref.clone();
        layout.pipeline.page_content = Some(slot.content.clone());
        if page_slots_changed || projection_changed || content_artifact_changed {
            layout.pipeline.stage = MangaPagePipelineStage::Adaptation;
            layout.pipeline.status = MangaPagePipelineStatus::Pending;
            layout.pipeline.error = None;
        }
        layout
            .pipeline
            .stage_fingerprints
            .insert("content".into(), content_input_fingerprint.clone());
        let (image_prompt, dialogue_text, characters_in_frame, status) = existing
            .map(|row| {
                let status = if row.generated_image_id.is_some()
                    || (!page_slots_changed && !projection_changed && !content_artifact_changed)
                {
                    row.status.clone()
                } else {
                    "pending".to_string()
                };
                (
                    row.image_prompt,
                    row.dialogue_text,
                    row.characters_in_frame,
                    status,
                )
            })
            .unwrap_or_else(|| (String::new(), None, None, "pending".to_string()));
        drafts.push(MangaPagePromptSyncDraft {
            project_id,
            chapter_id,
            page_number,
            image_prompt,
            dialogue_text,
            characters_in_frame,
            layout: Some(serde_json::to_value(layout)?),
            status,
        });
        content_artifacts.push((slot.page_number, content_payload, content_input_fingerprint));
    }

    manga::sync_manga_page_prompts_by_chapter(db, project_id, chapter_id, drafts, now).await?;
    for (page_number, payload, input_fingerprint) in content_artifacts {
        manga::upsert_manga_pipeline_artifact(
            db,
            MangaPipelineArtifactDraft {
                project_id,
                chapter_id,
                stage: MangaPipelineArtifactStage::PageContent,
                page_number: Some(page_number),
                input_fingerprint,
                payload,
                stale: false,
            },
            now,
        )
        .await?;
    }
    Ok(())
}
