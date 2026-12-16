use a4n_db::canvas::{
    canvas_text_asset_versions_record, canvas_text_assets_by_project_record,
    upsert_canvas_text_asset_record,
};
use a4n_domain::canvas::{CanvasTextAssetRecord, CanvasTextAssetRecordInput};
use a4n_project_mutation_worker_contract::{
    CanvasTextAssetSummary, CanvasTextAssetVersionSummary, ListCanvasTextAssetVersionsInput,
    ListCanvasTextAssetsInput, PROJECT_TEXT_ASSET_LIST_OPERATION,
    PROJECT_TEXT_ASSET_SAVE_OPERATION, PROJECT_TEXT_ASSET_VERSIONS_OPERATION,
    SaveCanvasTextAssetInput,
};
use a4n_worker_db_adapter::map_canvas_db_error;

use super::{
    HeaderMap, Json, ProjectAccessRole, Response, State, WorkerEnvelope, WorkerFailure,
    WorkerState, command_response, project_scope,
};

pub(super) async fn list(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<ListCanvasTextAssetsInput>>,
) -> Response {
    let owner = &state;
    command_response(&state, &headers, request, |request| async move {
        let project_id = owner
            .authorize_text_asset(
                &request,
                PROJECT_TEXT_ASSET_LIST_OPERATION,
                request.payload.project_id,
                ProjectAccessRole::Viewer,
            )
            .await?;
        let assets = canvas_text_assets_by_project_record(owner.database.executor(), project_id)
            .await
            .map_err(map_canvas_db_error)?;
        Ok(assets.into_iter().map(summary).collect::<Vec<_>>())
    })
    .await
}

pub(super) async fn versions(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<ListCanvasTextAssetVersionsInput>>,
) -> Response {
    let owner = &state;
    command_response(&state, &headers, request, |request| async move {
        let project_id = owner
            .authorize_text_asset(
                &request,
                PROJECT_TEXT_ASSET_VERSIONS_OPERATION,
                request.payload.project_id,
                ProjectAccessRole::Viewer,
            )
            .await?;
        let versions = canvas_text_asset_versions_record(
            owner.database.executor(),
            project_id,
            request.payload.asset_id,
        )
        .await
        .map_err(map_canvas_db_error)?;
        Ok(versions
            .into_iter()
            .map(|version| CanvasTextAssetVersionSummary {
                version: version.version,
                content: version.content,
                content_hash: version.content_hash,
                created_at: version.created_at.to_string(),
            })
            .collect::<Vec<_>>())
    })
    .await
}

pub(super) async fn save(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<SaveCanvasTextAssetInput>>,
) -> Response {
    let owner = &state;
    command_response(&state, &headers, request, |request| async move {
        let project_id = owner
            .authorize_text_asset(
                &request,
                PROJECT_TEXT_ASSET_SAVE_OPERATION,
                request.payload.project_id,
                ProjectAccessRole::Editor,
            )
            .await?;
        let asset = request.payload.text_asset;
        if asset.id.is_some() && asset.expected_version.is_none() {
            return Err(WorkerFailure::invalid_request(
                "更新文本素材必须提供 expected_version",
            ));
        }
        let record = upsert_canvas_text_asset_record(
            owner.database.executor(),
            project_id,
            CanvasTextAssetRecordInput {
                id: asset.id,
                expected_version: asset.expected_version,
                title: asset.title,
                text_kind: asset.text_kind,
                content: asset.content,
            },
            chrono::Utc::now().naive_utc(),
        )
        .await
        .map_err(map_canvas_db_error)?;
        Ok(summary(record))
    })
    .await
}

impl WorkerState {
    async fn authorize_text_asset<T: serde::Serialize>(
        &self,
        request: &WorkerEnvelope<T>,
        operation: &str,
        project_id: i64,
        role: ProjectAccessRole,
    ) -> Result<i64, WorkerFailure> {
        let project_id = project_scope(request, operation, project_id)?;
        let user_id = request.principal.require_user_id()?;
        a4n_db::collaboration::verify_project_permission(
            self.database.executor(),
            project_id,
            user_id,
            role,
        )
        .await
        .map_err(a4n_worker_db_adapter::map_collaboration_db_error)?;
        Ok(project_id)
    }
}

fn summary(asset: CanvasTextAssetRecord) -> CanvasTextAssetSummary {
    CanvasTextAssetSummary {
        id: asset.id,
        project_id: asset.project_id,
        title: asset.title,
        text_kind: asset.text_kind,
        content: asset.content,
        content_hash: asset.content_hash,
        current_version: asset.current_version,
        updated_at: asset.updated_at.to_string(),
    }
}
