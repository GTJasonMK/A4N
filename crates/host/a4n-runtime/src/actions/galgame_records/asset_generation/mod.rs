use super::GalgameProjectInput;
use crate::AppState;

use super::{GalgameAssetGenerationSummary, GalgameAssetPlan, RunGalgameAssetGenerationInput};

use crate::actions::{image_generation, portrait_generation};
use a4n_api_contract::{
    image_generation::GenerateGalgameImageInput, portrait::GeneratePortraitInput,
};
use a4n_domain::galgame::GalgameGenerationTargetKind;
use a4n_error::AppError;
use a4n_galgame_host_contract::GalgameAssetGenerationHostPort;
use async_trait::async_trait;

pub async fn plan_galgame_assets(
    state: &AppState,
    user_id: i64,
    input: GalgameProjectInput,
) -> Result<GalgameAssetPlan, String> {
    state
        .galgame_asset_plan_application()
        .plan(user_id, input.project_id)
        .await
        .map_err(|err| err.to_string())
}

pub async fn run_galgame_asset_generation(
    state: &AppState,
    user_id: i64,
    input: RunGalgameAssetGenerationInput,
) -> Result<GalgameAssetGenerationSummary, String> {
    let _active =
        crate::actions::package::retain_command_worker_call(state, "run_galgame_asset_generation")
            .await
            .map_err(crate::actions::app_error_message)?;
    let mut host_port = RuntimeGalgameAssetGenerationHostPort {
        state,
        user_id,
        project_id: input.project_id,
    };
    state
        .galgame_asset_generation_application()
        .run(&mut host_port, user_id, input)
        .await
        .map_err(crate::actions::app_error_message)
}

struct RuntimeGalgameAssetGenerationHostPort<'a> {
    state: &'a AppState,
    user_id: i64,
    project_id: i64,
}

#[async_trait]
impl GalgameAssetGenerationHostPort for RuntimeGalgameAssetGenerationHostPort<'_> {
    async fn render_image_prompt(
        &mut self,
        target_kind: GalgameGenerationTargetKind,
        variables: std::collections::HashMap<String, serde_json::Value>,
    ) -> Result<String, AppError> {
        let template_name = match target_kind {
            GalgameGenerationTargetKind::GalgameBackground => "galgame_background_image_prompt",
            GalgameGenerationTargetKind::GalgameCg => "galgame_event_cg_prompt",
            GalgameGenerationTargetKind::PortraitExpression => {
                return Err(AppError::Forbidden(
                    "Galgame 立绘使用人物立绘生成入口".into(),
                ));
            }
        };
        a4n_prompt::rendering::PromptRenderer::render_prompt_for_call(
            self.state,
            "galgame_records::run_galgame_visual_spec_generation",
            template_name,
            &variables,
            Some(self.project_id),
        )
        .await
        .map_err(|error| AppError::InvalidState {
            current: "galgame_prompt_renderer".to_string(),
            operation: error.to_string(),
        })
    }

    async fn generate_visual_image(
        &mut self,
        input: GenerateGalgameImageInput,
    ) -> Result<i64, AppError> {
        image_generation::generate_galgame_image(self.state, self.user_id, input)
            .await
            .map(|image| image.id)
            .map_err(generation_host_error)
    }

    async fn generate_portrait_image(
        &mut self,
        _generation_spec_id: i64,
        input: GeneratePortraitInput,
    ) -> Result<i64, AppError> {
        let root = self
            .state
            .project_access_application()
            .collaboration_root(self.project_id)
            .await?;
        if input.project_id != root.id {
            return Err(AppError::Forbidden(
                "Galgame 立绘生成请求超出当前根项目".into(),
            ));
        }
        portrait_generation::generate_portrait_inline(self.state, self.user_id, input)
            .await
            .map(|portrait| portrait.id)
            .map_err(generation_host_error)
    }
}

fn generation_host_error(operation: String) -> AppError {
    AppError::InvalidState {
        current: "galgame_asset_generation_host".to_string(),
        operation,
    }
}
