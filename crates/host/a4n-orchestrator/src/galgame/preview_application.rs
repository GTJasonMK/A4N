use a4n_api_contract::galgame::PreviewGalgamePipelineInput;
use a4n_error::AppError;
use a4n_galgame_host_contract::pipeline::{
    GalgamePipelinePreviewApplicationPort, GalgamePipelinePreviewPlan, GalgamePipelinePreviewStep,
    GalgamePipelineRecordsPort, GalgamePreviewStage,
};
use a4n_prompt::rendering::PromptRenderer;
use futures::future::try_join_all;
use serde_json::Value;

use crate::OrchestratorContext;

#[async_trait::async_trait]
impl GalgamePipelinePreviewApplicationPort for OrchestratorContext {
    async fn preview(
        &self,
        user_id: i64,
        input: PreviewGalgamePipelineInput,
        prompt_renderer: &dyn PromptRenderer,
        records: &dyn GalgamePipelineRecordsPort,
    ) -> Result<Vec<GalgamePipelinePreviewStep>, AppError> {
        let project_id = input.project_id;
        match records.prepare_preview(user_id, input).await? {
            GalgamePipelinePreviewPlan::MissingAdaptations { chapters } => {
                try_join_all(chapters.into_iter().map(|chapter| async move {
                    let request = self
                        .preview_missing_galgame_adaptation_plan_request(
                            user_id,
                            project_id,
                            chapter.source_chapter_id,
                            prompt_renderer,
                        )
                        .await?;
                    Ok(GalgamePipelinePreviewStep {
                        key: format!("adaptation_plan:{}", chapter.source_chapter_id),
                        title: format!("第 {} 章改编计划", chapter.chapter_number),
                        prompt_name: "chapter_media_adaptation_plan".into(),
                        request,
                    })
                }))
                .await
            }
            GalgamePipelinePreviewPlan::ModelStages {
                marked_projection,
                steps,
            } => {
                try_join_all(steps.into_iter().map(|step| {
                    render_stage(prompt_renderer, project_id, &marked_projection, step)
                }))
                .await
            }
            GalgamePipelinePreviewPlan::NoModelSteps => Ok(Vec::new()),
        }
    }
}

async fn render_stage(
    prompt_renderer: &dyn PromptRenderer,
    project_id: i64,
    projection: &Value,
    step: GalgamePreviewStage,
) -> Result<GalgamePipelinePreviewStep, AppError> {
    let info = step.stage.info();
    let request = super::prompt_request::build_stage_request(
        prompt_renderer,
        project_id,
        info.prompt_name,
        projection,
        step.user_prompt,
    )
    .await
    .map_err(|error| AppError::InvalidState {
        current: "galgame_preview_prompt".into(),
        operation: error.to_string(),
    })?;
    Ok(GalgamePipelinePreviewStep {
        key: info.stage.key().into(),
        title: info.title.into(),
        prompt_name: info.prompt_name.into(),
        request,
    })
}
