use a4n_domain::galgame::GalgameAssetPlanSpecRecordInput;

#[derive(Debug, Clone, Copy)]
pub(super) enum GalgameAssetPlanGroup {
    Background,
    PortraitExpression,
    EventCg,
}

#[derive(Debug, Clone)]
pub(super) struct GalgameAssetPlanItemDraft {
    pub(super) group: GalgameAssetPlanGroup,
    pub(super) label: String,
    pub(super) source_label: String,
    pub(super) record_input: GalgameAssetPlanSpecRecordInput,
}
