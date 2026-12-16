pub fn validate_manga_page_scope(
    page_number: Option<u32>,
    stop_after: Option<a4n_api_contract::manga::MangaPipelineStopAfter>,
) -> Result<(), a4n_error::AppError> {
    if page_number == Some(0) {
        return Err(a4n_error::AppError::InvalidArgument(
            "漫画页码必须大于 0".into(),
        ));
    }
    if page_number.is_some()
        && matches!(
            stop_after,
            Some(a4n_api_contract::manga::MangaPipelineStopAfter::PageSlots)
        )
    {
        return Err(a4n_error::AppError::InvalidArgument(
            "分页规划是整章步骤，不能限定单页".into(),
        ));
    }
    Ok(())
}

pub fn is_manga_visual_design_range(
    run_stage: Option<a4n_domain::manga::MangaPipelineArtifactStage>,
    stop_after: Option<a4n_api_contract::manga::MangaPipelineStopAfter>,
) -> bool {
    run_stage == Some(a4n_domain::manga::MangaPipelineArtifactStage::Storyboard)
        && stop_after == Some(a4n_api_contract::manga::MangaPipelineStopAfter::ReferenceDiscovery)
}
