mod persistence;
pub(crate) mod records;
mod references;
mod types;
mod validation;

pub use persistence::{
    canvas_graph_version, canvas_text_asset_versions_by_project_record,
    canvas_text_asset_versions_record, canvas_text_assets_by_project_record,
    get_or_create_canvas_graph_record, save_canvas_graph_record, upsert_canvas_text_asset_record,
};
pub use types::{
    CanvasEdgeRecordInput, CanvasGraphRecordDocument, CanvasGraphRecordInput,
    CanvasGraphRecordSaveResult, CanvasNodeRecordInput,
};
pub use validation::{
    canvas_record_topological_node_ids, validate_canvas_record_document_edge_contract,
    validate_canvas_record_document_is_dag, validate_canvas_record_viewport_json,
};

#[cfg(test)]
use a4n_domain::CanvasNodeRefKind;
#[cfg(test)]
use persistence::GRAPH_KIND_VIDEO_STUDIO;
#[cfg(test)]
use validation::validate_canvas_graph_record_input;
#[cfg(test)]
use validation::validate_canvas_record_node_ref_shape;

#[cfg(test)]
mod tests;
