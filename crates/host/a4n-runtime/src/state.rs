//! 应用全局运行时状态。
//!
//! 这个状态不依赖 Tauri 或 Axum，用于让桌面端和 Web server 共享同一套
//! services、engine、队列和存储初始化逻辑。

mod app;
mod application_ports;
mod database;
mod profile;
#[cfg(feature = "embedded-prompt")]
mod prompt_engine;
mod rag;

pub use app::{AppState, RuntimeBootstrap};
pub use application_ports::ApplicationPorts;
pub use application_ports::{
    AgentApplicationPorts, CanvasApplicationPorts, ExternalImportApplicationPorts,
    GalgameApplicationPorts, MangaApplicationPorts, VideoApplicationPorts,
};
pub use profile::{RuntimeProfile, RuntimeRole};

#[cfg(test)]
mod tests;
