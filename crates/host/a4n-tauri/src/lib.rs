#![cfg(mobile)]

#[path = "commands/frontend_state.rs"]
mod frontend_state;
mod mobile;

#[tauri::mobile_entry_point]
pub fn run() {
    mobile::run();
}
