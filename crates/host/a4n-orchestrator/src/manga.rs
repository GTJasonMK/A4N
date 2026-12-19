//! 漫画导演计划驱动的七阶段生成流水线与漫画提示词账本。

mod application;
#[cfg(test)]
mod pipeline;
mod prompt_optimization;
mod record_errors;

pub(crate) use record_errors::manga_prompt_record_error;
