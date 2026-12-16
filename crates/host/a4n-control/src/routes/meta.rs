use a4n_api_contract::command_manifest::{
    API_COMMANDS, COMMAND_MANIFEST_VERSION, CommandDescriptor, CommandManifest, HOST_IDENTITY,
    command_descriptor, command_manifest,
};
use a4n_api_contract::package::{PackageCatalog, package_catalog};
use a4n_runtime::host_api::package::{
    FrontendModuleManifest, SignedFrontendModule, frontend_module_manifest, read_frontend_module,
};
use axum::extract::{Path, Query, State};
use axum::{
    Json,
    http::{HeaderMap, header},
    response::IntoResponse,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::auth::authenticated_user;
use super::error::ApiError;
use crate::state::ServerState;

pub(super) async fn get() -> Json<Value> {
    Json(json!({
        "host": HOST_IDENTITY,
        "server_version": env!("CARGO_PKG_VERSION"),
        "api_contract_version": 1,
        "command_manifest_version": COMMAND_MANIFEST_VERSION,
        "command_count": API_COMMANDS.len(),
        "transports": ["http", "sse"],
        "features": ["host-api", "generation-tasks", "media", "command-discovery"],
    }))
}

pub(super) async fn commands() -> Json<CommandManifest> {
    Json(command_manifest(None, None, None))
}

pub(super) async fn packages() -> Json<PackageCatalog> {
    Json(package_catalog())
}

pub(super) async fn frontend_modules(
    State(state): State<ServerState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    authenticated_user(&state, &headers).await?;
    let manifest: FrontendModuleManifest = frontend_module_manifest(state.runtime()).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(manifest)))
}

#[derive(Deserialize)]
pub(super) struct FrontendModuleQuery {
    manifest_sha256: String,
}

pub(super) async fn frontend_module_file(
    State(state): State<ServerState>,
    Path(module_id): Path<String>,
    Query(input): Query<FrontendModuleQuery>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    authenticated_user(&state, &headers).await?;
    let artifact: SignedFrontendModule =
        read_frontend_module(state.runtime(), &module_id, &input.manifest_sha256).await?;
    Ok((
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        Json(artifact),
    ))
}

pub(super) async fn command(
    Path(command): Path<String>,
) -> Result<Json<CommandDescriptor>, ApiError> {
    command_descriptor(&command)
        .map(Json)
        .ok_or_else(|| ApiError::not_found(format!("未知 Host API 命令: {command}")))
}
