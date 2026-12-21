use std::collections::HashSet;

use a4n_domain::{
    manga::{
        MangaPageContentDraftV1, MangaPageOutlineV1, MangaPageSlotsV1, MangaPipelineArtifactRecord,
        MangaPipelineArtifactStage, page_contracts::validate_adaptation_beat_coverage,
    },
    media_authoring::{AdaptationBeatRef, PreparedAdaptation},
    source_spans::SourceSpan,
};
use a4n_error::AppError;
use serde_json::Value;

pub fn parse_manga_page_slots(
    value: &Value,
    adaptation: &PreparedAdaptation,
    source_spans: &[SourceSpan],
    context: &str,
) -> Result<MangaPageSlotsV1, AppError> {
    let slots: MangaPageSlotsV1 = serde_json::from_value(value.clone()).map_err(|error| {
        AppError::InvalidArgument(format!(
            "{context} 不符合 manga_page_slots_v1 合同: {error}"
        ))
    })?;
    validate_manga_page_slots(&slots, adaptation, source_spans, context)?;
    Ok(slots)
}

pub fn validate_manga_page_slots(
    slots: &MangaPageSlotsV1,
    adaptation: &PreparedAdaptation,
    source_spans: &[SourceSpan],
    context: &str,
) -> Result<(), AppError> {
    slots
        .validate()
        .map_err(|error| AppError::InvalidArgument(format!("{context}: {error}")))?;
    validate_page_assignments(
        slots.pages.iter().map(|page| {
            (
                page.content.source_span_ids.as_slice(),
                page.content.beat_refs.as_slice(),
            )
        }),
        slots.pages.len(),
        adaptation,
        source_spans,
        context,
    )
}

pub fn resolve_manga_page_slots(
    mut slots: MangaPageSlotsV1,
    artifacts: &[MangaPipelineArtifactRecord],
    adaptation: &PreparedAdaptation,
    source_spans: &[SourceSpan],
) -> Result<MangaPageSlotsV1, AppError> {
    for slot in &mut slots.pages {
        if let Some(artifact) = artifacts.iter().find(|artifact| {
            artifact.stage == MangaPipelineArtifactStage::PageContent
                && artifact.page_number == Some(slot.page_number)
                && !artifact.stale
        }) {
            slot.content = serde_json::from_value(artifact.payload.clone())?;
        }
    }
    validate_manga_page_slots(&slots, adaptation, source_spans, "manga_page_slots")?;
    Ok(slots)
}

pub fn parse_manga_page_outline(
    value: &Value,
    adaptation: &PreparedAdaptation,
    source_spans: &[SourceSpan],
) -> Result<MangaPageOutlineV1, AppError> {
    let outline: MangaPageOutlineV1 = serde_json::from_value(value.clone())?;
    outline.validate().map_err(AppError::InvalidArgument)?;
    validate_page_assignments(
        outline
            .pages
            .iter()
            .map(|page| (page.source_span_ids.as_slice(), page.beat_refs.as_slice())),
        outline.pages.len(),
        adaptation,
        source_spans,
        "manga_page_outline",
    )?;
    Ok(outline)
}

pub fn parse_manga_page_content(
    value: &Value,
    outline: &MangaPageOutlineV1,
    index: usize,
) -> Result<MangaPageContentDraftV1, AppError> {
    let draft: MangaPageContentDraftV1 = serde_json::from_value(value.clone())?;
    outline
        .page_slot(index, draft.clone())
        .map_err(AppError::InvalidArgument)?;
    Ok(draft)
}

fn validate_page_assignments<'a>(
    pages: impl Iterator<Item = (&'a [String], &'a [AdaptationBeatRef])> + Clone,
    page_count: usize,
    adaptation: &PreparedAdaptation,
    source_spans: &[SourceSpan],
    context: &str,
) -> Result<(), AppError> {
    let planned_page_count = adaptation
        .plan
        .validate_manga_page_count()
        .map_err(AppError::InvalidArgument)? as usize;
    if page_count != planned_page_count {
        return Err(AppError::InvalidArgument(format!(
            "{context} 必须生成 {planned_page_count} 页，实际为 {} 页",
            page_count
        )));
    }

    let available_spans = source_spans
        .iter()
        .map(|span| span.id.as_str())
        .collect::<HashSet<_>>();
    for (page_index, (source_span_ids, _)) in pages.clone().enumerate() {
        for span_id in source_span_ids {
            if !available_spans.contains(span_id.as_str()) {
                return Err(AppError::InvalidArgument(format!(
                    "{context} pages[{page_index}] 引用了不存在的 source_span_id: {span_id}"
                )));
            }
        }
    }
    let mut beat_refs = pages.enumerate().flat_map(|(page_index, (_, beats))| {
        beats.iter().map(move |beat| (Some(page_index), beat))
    });
    validate_adaptation_beat_coverage(&mut beat_refs, adaptation, context)
}
