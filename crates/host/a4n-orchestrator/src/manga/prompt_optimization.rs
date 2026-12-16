//! 漫画整页提示词优化 application。

mod contracts;
mod execution;
mod request;
pub(crate) use request::manga_prompt_optimization_output_schema;

pub use contracts::MangaPromptOptimizationInput;

#[cfg(test)]
mod tests;
