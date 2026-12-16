//! Template compilation, registry and versioned prompt execution.

mod engine;
mod markdown;
mod registry;
mod rendering;
pub mod service;
mod tera_engine;
pub mod version_store;

pub use tera_engine::{TeraPromptEngine, render_definition, validate_source_templates};

#[cfg(feature = "embedded")]
mod embedded;
