pub mod adaptation;
pub mod bindings;
mod drawing_prompt;
mod output_schema;
mod outputs;
mod page_plan;
pub mod prompt;
pub mod reference_discovery;
mod scope;
pub mod state;

pub use drawing_prompt::page_drawing_prompt_from_response;
pub use output_schema::output_schema;
pub use outputs::{manga_stage_output_exists_error, reuse_manga_page_slots};
pub use page_plan::parse_manga_page_plan;
pub use scope::{is_manga_visual_design_range, validate_manga_page_scope};
