use a4n_process_catalog::{SignedFrontendModule, capability_frontend_modules};
use a4n_runtime::host_api::{auth_records, package};
use serde_json::Value;
use tauri::State;

#[tauri::command]
pub async fn invoke_host_command(
    state: State<'_, a4n_runtime::AppState>,
    command: String,
    args: Value,
    user_id: i64,
) -> Result<Value, Value> {
    if let Some(result) =
        a4n_control::dispatch_generation_start(&state, user_id, &args, &command).await
    {
        return match result {
            Ok(handle) => Ok(serde_json::to_value(handle)
                .expect("generation task handle must serialize to JSON")),
            Err(error) => {
                Err(serde_json::to_value(error)
                    .expect("generation host error must serialize to JSON"))
            }
        };
    }

    a4n_control::dispatch_runtime_command_value(&state, user_id, args, command).await
}

#[tauri::command]
pub async fn get_frontend_module_manifest(
    state: State<'_, a4n_runtime::AppState>,
    caller_user_id: i64,
) -> Result<package::FrontendModuleManifest, String> {
    auth_records::get_current_user(&state, caller_user_id)
        .await
        .map_err(|error| error.to_string())?;
    package::frontend_module_manifest(&state)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn load_frontend_module(
    state: State<'_, a4n_runtime::AppState>,
    caller_user_id: i64,
    module_id: String,
    manifest_sha256: String,
) -> Result<String, String> {
    auth_records::get_current_user(&state, caller_user_id)
        .await
        .map_err(|error| error.to_string())?;
    package::read_frontend_module(&state, &module_id, &manifest_sha256)
        .await
        .map(|artifact| artifact.source)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn verify_frontend_module(
    module_id: String,
    manifest_sha256: String,
    artifact: SignedFrontendModule,
) -> Result<String, String> {
    let modules = capability_frontend_modules()?;
    let module = modules
        .iter()
        .find(|module| module.id == module_id)
        .ok_or("未知能力模块")?;
    artifact.verify(module, &manifest_sha256)?;
    Ok(artifact.source)
}
