use std::collections::HashSet;

use a4n_domain::manga::{MangaPageAdaptationV1, MangaPageContentV1, MangaPageV4};
use a4n_error::AppError;
use serde_json::Value;

pub fn parse_manga_page_adaptation(
    value: &Value,
    content: &MangaPageContentV1,
    context: &str,
) -> Result<MangaPageAdaptationV1, AppError> {
    let adaptation: MangaPageAdaptationV1 =
        serde_json::from_value(value.clone()).map_err(|error| {
            AppError::InvalidArgument(format!("{context} 不符合页面改编计划合同: {error}"))
        })?;
    adaptation
        .validate(content)
        .map_err(|error| AppError::InvalidArgument(format!("{context}: {error}")))?;
    if adaptation.beat_refs.iter().collect::<HashSet<_>>()
        != content.beat_refs.iter().collect::<HashSet<_>>()
    {
        return Err(AppError::InvalidArgument(format!(
            "{context} 必须覆盖页面内容中的全部 beat_refs"
        )));
    }
    Ok(adaptation)
}

pub fn parse_manga_page_storyboard(
    value: &Value,
    page_number: u32,
    content: &MangaPageContentV1,
    adaptation: &MangaPageAdaptationV1,
    context: &str,
) -> Result<MangaPageV4, AppError> {
    let page: MangaPageV4 = serde_json::from_value(value.clone()).map_err(|error| {
        AppError::InvalidArgument(format!(
            "{context} 不符合 manga_page_storyboard 合同: {error}"
        ))
    })?;
    page.validate()
        .map_err(|error| AppError::InvalidArgument(format!("{context}: {error}")))?;
    if page.page_number != page_number {
        return Err(AppError::InvalidArgument(format!(
            "{context} page_number 必须等于 {page_number}"
        )));
    }
    if page.entry_state != content.entry_state || page.exit_state != content.exit_state {
        return Err(AppError::InvalidArgument(format!(
            "{context} entry_state 和 exit_state 必须沿用页面内容合同"
        )));
    }
    if page.beat_refs.iter().collect::<HashSet<_>>()
        != adaptation.beat_refs.iter().collect::<HashSet<_>>()
    {
        return Err(AppError::InvalidArgument(format!(
            "{context} 必须覆盖页面改编计划中的全部 beat_refs"
        )));
    }
    Ok(page)
}
