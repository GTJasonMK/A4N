use a4n_domain::collaboration::ProjectAccessRole;
use a4n_error::AppError;
use a4n_galgame_core::script::load_galgame_context;

use crate::GalgameRecordWorker;

use super::GalgameAssetPlan;
use super::collection::collect_galgame_asset_plan_drafts;
use super::persistence::persist_galgame_asset_plan;

impl GalgameRecordWorker {
    pub(crate) async fn plan_galgame_assets(
        &self,
        user_id: i64,
        project_id: i64,
    ) -> Result<GalgameAssetPlan, AppError> {
        self.verify_project_access(user_id, project_id, ProjectAccessRole::Editor)
            .await?;
        let context = load_galgame_context(self.database.executor(), project_id).await?;
        let read_model = a4n_db::galgame::galgame_asset_planning_read_model(
            self.database.executor(),
            context.project.id,
        )
        .await
        .map_err(AppError::from)?
        .ok_or_else(|| AppError::NotFound(format!("Galgame 剧本不存在: {project_id}")))?;
        if read_model.scenes.is_empty() {
            return Err(AppError::InvalidState {
                current: "galgame_script_has_no_scenes".to_string(),
                operation: "plan_galgame_assets".to_string(),
            });
        }
        let item_drafts = collect_galgame_asset_plan_drafts(&context, read_model)?;
        persist_galgame_asset_plan(&self.database, context.project.id, item_drafts).await
    }
}
