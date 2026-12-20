#[cfg(not(mobile))]
mod app;
#[cfg(not(mobile))]
mod command_registry;
#[cfg(not(mobile))]
mod commands;
#[cfg(not(mobile))]
mod environment;
#[cfg(not(mobile))]
mod logging;
#[cfg(not(mobile))]
mod media_protocol;
#[cfg(not(mobile))]
mod server_process;
#[cfg(not(mobile))]
mod setup;
#[cfg(not(mobile))]
mod video_rendering;
#[cfg(not(mobile))]
mod window;

#[cfg(not(mobile))]
fn main() {
    video_rendering::run(app::run);
}

#[cfg(mobile)]
fn main() {
    a4n_tauri_lib::run();
}
