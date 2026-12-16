mod page_pipeline;

pub(crate) use a4n_manga_core::pipeline::page_drawing_prompt_from_response;
pub(crate) use page_pipeline::{
    parse_manga_page_adaptation, parse_manga_page_content, parse_manga_page_outline,
    parse_manga_page_slots, parse_manga_page_storyboard, resolve_manga_page_slots,
    reuse_manga_page_slots, validate_manga_page_slots,
};
#[cfg(test)]
pub(in crate::manga) mod tests;
#[cfg(test)]
pub(crate) use a4n_manga_core::pipeline::output_schema;
