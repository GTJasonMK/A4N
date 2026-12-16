use a4n_api_contract::canvas::ProjectTextAssetApplicationPort;
use a4n_error::AppError;
use a4n_project_mutation_worker_contract::{
    CanvasTextAssetSummary, CanvasTextAssetVersionSummary, ListCanvasTextAssetVersionsInput,
    ListCanvasTextAssetsInput, PROJECT_TEXT_ASSET_LIST_OPERATION,
    PROJECT_TEXT_ASSET_SAVE_OPERATION, PROJECT_TEXT_ASSET_VERSIONS_OPERATION,
    SaveCanvasTextAssetInput,
};

use super::ProjectMutationWorkerClient;

#[async_trait::async_trait]
impl ProjectTextAssetApplicationPort for ProjectMutationWorkerClient {
    async fn list_text_assets(
        &self,
        user_id: i64,
        input: ListCanvasTextAssetsInput,
    ) -> Result<Vec<CanvasTextAssetSummary>, AppError> {
        self.command(
            user_id,
            Some(input.project_id),
            PROJECT_TEXT_ASSET_LIST_OPERATION,
            input,
        )
        .await
    }

    async fn list_text_asset_versions(
        &self,
        user_id: i64,
        input: ListCanvasTextAssetVersionsInput,
    ) -> Result<Vec<CanvasTextAssetVersionSummary>, AppError> {
        self.command(
            user_id,
            Some(input.project_id),
            PROJECT_TEXT_ASSET_VERSIONS_OPERATION,
            input,
        )
        .await
    }

    async fn save_text_asset(
        &self,
        user_id: i64,
        input: SaveCanvasTextAssetInput,
    ) -> Result<CanvasTextAssetSummary, AppError> {
        self.command(
            user_id,
            Some(input.project_id),
            PROJECT_TEXT_ASSET_SAVE_OPERATION,
            input,
        )
        .await
    }
}
