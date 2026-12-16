mod metadata;

pub(in crate::manga) use a4n_manga_core::pipeline::bindings::page_reference_bindings;
pub(in crate::manga) use a4n_manga_core::pipeline::reference_discovery::{
    manga_page_reference_discovery_candidates, parse_manga_page_reference_discovery,
};
pub(in crate::manga) use a4n_manga_core::validate_saved_manga_page_reference_discovery;
pub(in crate::manga) use metadata::manga_reference_assets_json;
