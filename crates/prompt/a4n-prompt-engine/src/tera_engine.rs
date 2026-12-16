//! Tera 提示词引擎。
//!
//! 从 Markdown 目录加载默认提示词，解析模板本地字段和中央 registry 元数据，
//! 并支持区域引用、版本、Git 持久化与变量校验。项目配置由调用方按快照提供。

mod git_persistence;
mod loader;
mod mutation {
    mod batch;
    mod reset;
    mod update;
    mod validation;
}
mod definition;
mod operations;
mod state;
pub(crate) mod variables;
mod variables_metadata;
mod version;

#[cfg(test)]
mod tests;

pub use definition::{render_definition, validate_source_templates};
pub use state::TeraPromptEngine;
