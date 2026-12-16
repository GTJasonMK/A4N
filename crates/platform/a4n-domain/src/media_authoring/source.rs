use a4n_error::AppError;

use crate::{chapter::ResolvedChapterSource, source_spans::source_spans_for_content};

use super::{
    AdaptationPlanV1, AdaptationTarget, AuthoringDocumentKind, AuthoringDocumentRecord,
    AuthoringDocumentStatus, AuthoringSourceRef,
};

#[derive(Clone)]
pub struct PreparedAdaptation {
    pub record: AuthoringDocumentRecord,
    pub plan: AdaptationPlanV1,
}

pub fn authoring_source(source: &ResolvedChapterSource) -> Result<AuthoringSourceRef, AppError> {
    let (Some(snapshot_id), Some(chapter_id)) =
        (source.source_snapshot_id, source.source_snapshot_chapter_id)
    else {
        return Err(AppError::InvalidArgument(
            "媒体改编必须使用派生项目的原文快照".into(),
        ));
    };
    Ok(AuthoringSourceRef {
        root_project_id: source.root_project_id,
        source_chapter_id: source.source_chapter_id,
        source_snapshot_id: snapshot_id,
        source_snapshot_chapter_id: chapter_id,
        content_sha256: source.content_sha256.clone(),
    })
}

pub fn parse_adaptation(
    record: AuthoringDocumentRecord,
    source: &ResolvedChapterSource,
    target: AdaptationTarget,
) -> Result<PreparedAdaptation, AppError> {
    if record.project_id != source.requested_project_id
        || Some(record.source_snapshot_id) != source.source_snapshot_id
        || record.source_chapter_id != Some(source.source_chapter_id)
        || record.kind != AuthoringDocumentKind::AdaptationPlan
        || record.inputs.sources != vec![authoring_source(source)?]
    {
        return Err(AppError::InvalidState {
            current: "adaptation_source_changed".into(),
            operation: "来源已变化，请先更新并采用本项目的改编计划".into(),
        });
    }
    let plan: AdaptationPlanV1 = serde_json::from_value(record.document.clone())?;
    if plan.target != target {
        return Err(AppError::InvalidArgument("改编计划目标媒介不一致".into()));
    }
    let spans = source_spans_for_content(
        source.source_chapter_id,
        source.chapter_number,
        &source.content,
    );
    plan.validate(&spans.into_iter().map(|span| span.id).collect())
        .map_err(AppError::InvalidArgument)?;
    Ok(PreparedAdaptation { record, plan })
}

pub fn require_manga_adaptation(
    adaptation: Option<PreparedAdaptation>,
    preprocessing_fingerprint: &str,
) -> Result<PreparedAdaptation, AppError> {
    let adaptation = adaptation
        .filter(|prepared| prepared.record.status == AuthoringDocumentStatus::Adopted)
        .ok_or_else(|| AppError::InvalidState {
            current: "manga_adaptation_plan_not_adopted".into(),
            operation: "请先保存并采用漫画改编计划".into(),
        })?;
    if adaptation
        .record
        .inputs
        .preprocessing_fingerprint
        .as_deref()
        != Some(preprocessing_fingerprint)
    {
        return Err(AppError::InvalidState {
            current: "manga_adaptation_preprocessing_changed".into(),
            operation: "请先重新生成并采用漫画改编计划".into(),
        });
    }
    adaptation
        .plan
        .validate_manga_page_count()
        .map_err(|error| AppError::InvalidState {
            current: "manga_adaptation_page_count_missing".into(),
            operation: format!("请先在漫画改编计划中设置页数：{error}"),
        })?;
    Ok(adaptation)
}
