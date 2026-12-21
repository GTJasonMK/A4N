use std::collections::HashSet;

use crate::{
    manga::MangaPagePlanV4,
    media_authoring::{AdaptationBeatRef, AdaptationImportance, PreparedAdaptation},
};
use a4n_error::AppError;
use serde_json::Value;

pub fn parse_manga_page_plan(
    json: &Value,
    adaptation: &PreparedAdaptation,
    context: &str,
) -> Result<MangaPagePlanV4, AppError> {
    let plan: MangaPagePlanV4 = serde_json::from_value(json.clone()).map_err(|error| {
        AppError::InvalidArgument(format!("{context} 不符合 manga_page_plan_v4 合同: {error}"))
    })?;
    plan.validate()
        .map_err(|error| AppError::InvalidArgument(format!("{context}: {error}")))?;
    if plan.adaptation_plan_id != adaptation.record.id
        || plan.adaptation_plan_revision != adaptation.record.revision
    {
        return Err(AppError::InvalidArgument(format!(
            "{context} 改编计划身份不一致: expected id={} revision={}, actual id={} revision={}",
            adaptation.record.id,
            adaptation.record.revision,
            plan.adaptation_plan_id,
            plan.adaptation_plan_revision
        )));
    }
    let planned_page_count = adaptation
        .plan
        .validate_manga_page_count()
        .map_err(AppError::InvalidArgument)? as usize;
    if plan.pages.len() != planned_page_count {
        return Err(AppError::InvalidArgument(format!(
            "{context} 必须包含 {planned_page_count} 页，实际为 {} 页",
            plan.pages.len()
        )));
    }
    let mut beat_refs = plan
        .pages
        .iter()
        .flat_map(|page| page.beat_refs.iter().map(|beat| (None, beat)));
    validate_adaptation_beat_coverage(&mut beat_refs, adaptation, context)?;
    Ok(plan)
}

pub fn validate_adaptation_beat_coverage<'a>(
    beat_refs: &mut dyn Iterator<Item = (Option<usize>, &'a AdaptationBeatRef)>,
    adaptation: &PreparedAdaptation,
    context: &str,
) -> Result<(), AppError> {
    let available = adaptation.plan.units.iter().flat_map(|unit| {
        unit.beats
            .iter()
            .map(move |beat| ((unit.id.as_str(), beat.id.as_str()), beat.importance))
    });
    let available_refs = available
        .clone()
        .map(|(key, _)| key)
        .collect::<HashSet<_>>();
    let mut used = HashSet::new();
    for (page_index, beat) in beat_refs {
        let key = (beat.unit_id.as_str(), beat.beat_id.as_str());
        if !available_refs.contains(&key) {
            let location = page_index
                .map(|index| format!(" pages[{index}]"))
                .unwrap_or_default();
            return Err(AppError::InvalidArgument(format!(
                "{context}{location} 引用了不存在的改编节拍: unit_id={}, beat_id={}",
                beat.unit_id, beat.beat_id
            )));
        }
        used.insert(key);
    }
    for ((unit_id, beat_id), importance) in available {
        if importance == AdaptationImportance::Required && !used.contains(&(unit_id, beat_id)) {
            return Err(AppError::InvalidArgument(format!(
                "{context} 遗漏关键改编节拍: unit_id={unit_id}, beat_id={beat_id}"
            )));
        }
    }
    Ok(())
}
