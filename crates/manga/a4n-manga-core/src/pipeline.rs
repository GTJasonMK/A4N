pub mod adaptation;
pub mod bindings;
mod drawing_prompt;
mod outputs;
mod page_slots;
pub mod prompt;
pub mod reference_discovery;
mod scope;
pub mod state;

pub use drawing_prompt::page_drawing_prompt_from_response;
pub use outputs::{manga_stage_output_exists_error, reuse_manga_page_slots};
pub use page_slots::{
    parse_manga_page_content, parse_manga_page_outline, parse_manga_page_slots,
    resolve_manga_page_slots, validate_manga_page_slots,
};
pub use scope::{is_manga_visual_design_range, validate_manga_page_scope};
