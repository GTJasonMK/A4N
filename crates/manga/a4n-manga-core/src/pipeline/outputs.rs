use a4n_domain::{
    manga::{
        MangaPageSlotsV1, MangaPipelineArtifactRecord, MangaPipelineArtifactStage,
        page_contracts::parse_manga_page_slots,
    },
    media_authoring::PreparedAdaptation,
    source_spans::SourceSpan,
};
use a4n_error::AppError;

pub fn manga_stage_output_exists_error(
    stage: MangaPipelineArtifactStage,
    page_number: Option<u32>,
) -> AppError {
    let label = match stage {
        MangaPipelineArtifactStage::Preprocessing => "漫画预处理",
        MangaPipelineArtifactStage::PageSlots => "分页",
        MangaPipelineArtifactStage::PageContent => "页面内容",
        MangaPipelineArtifactStage::PageAdaptation => "页面改编",
        MangaPipelineArtifactStage::Storyboard => "分镜",
        MangaPipelineArtifactStage::ReferenceDiscovery => "参考图发现",
        MangaPipelineArtifactStage::ReferenceBindings => "参考图绑定",
        MangaPipelineArtifactStage::DrawingPrompt => "绘图提示词",
        MangaPipelineArtifactStage::Image => "页面成图",
    };
    let scope = page_number
        .map(|page| format!("第 {page} 页的"))
        .unwrap_or_else(|| "本章节的".to_string());
    AppError::InvalidState {
        current: format!("manga_stage_output_exists:{}", stage.key()),
        operation: format!("{scope}{label}产物已存在，请先删除后再生成"),
    }
}

pub fn reuse_manga_page_slots(
    artifact: &MangaPipelineArtifactRecord,
    adaptation: &PreparedAdaptation,
    source_spans: &[SourceSpan],
    explicit_regeneration: bool,
) -> Result<MangaPageSlotsV1, AppError> {
    if artifact.stale || explicit_regeneration {
        return Err(manga_stage_output_exists_error(
            MangaPipelineArtifactStage::PageSlots,
            None,
        ));
    }
    // Accepted artifacts survive request/prompt changes; only unpublished call checkpoints use request fingerprints.
    parse_manga_page_slots(
        &artifact.payload,
        adaptation,
        source_spans,
        "manga_page_slots",
    )
}
