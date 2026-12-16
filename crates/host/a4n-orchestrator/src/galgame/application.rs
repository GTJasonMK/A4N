use a4n_api_contract::galgame::{
    GalgamePipelineStatusSummary, GalgameProgressReporter, StartGalgamePipelineInput,
};
use a4n_domain::project::ProjectKind;
use a4n_error::AppError;
use a4n_galgame_host_contract::pipeline::validate_galgame_pipeline_stage_range;
use a4n_galgame_host_contract::pipeline::{GalgamePipelineRecordsPort, GalgamePipelineRunRequest};
use a4n_prompt::rendering::PromptRenderer;

use crate::{
    OrchestratorContext,
    workflow::{ListWorkflowRunsInput, WORKFLOW_STATUS_COMPLETED, WORKFLOW_STATUS_RUNNING},
};
use a4n_domain::collaboration::ProjectAccessRole;

use super::pipeline::run::GalgamePipelineHost;
use super::{
    GALGAME_PIPELINE_WORKFLOW_KIND, GalgamePipelineStartStage, GalgameScriptDetail,
    galgame_pipeline_workflow_run_input,
};

pub(super) struct GalgamePipelineApplicationInput<'a> {
    pub(super) request: StartGalgamePipelineInput,
    pub(super) progress_reporter: Option<GalgameProgressReporter>,
    pub(super) records: &'a dyn GalgamePipelineRecordsPort,
}

fn should_continue_completed_galgame_run(
    start_from_stage: Option<GalgamePipelineStartStage>,
) -> bool {
    matches!(
        start_from_stage,
        Some(
            GalgamePipelineStartStage::ScriptAdaptation
                | GalgamePipelineStartStage::CharacterStaging
                | GalgamePipelineStartStage::VisualPlanning
                | GalgamePipelineStartStage::PersistScript
        )
    )
}

impl OrchestratorContext {
    pub(crate) async fn verify_galgame_project_access(
        &self,
        user_id: i64,
        project_id: i64,
        role: ProjectAccessRole,
    ) -> Result<(), AppError> {
        self.verify_project_permission(project_id, user_id, role)
            .await
            .map(|_| ())
    }

    pub async fn cancel_galgame_pipeline_for_user_validated(
        &self,
        user_id: i64,
        project_id: i64,
    ) -> Result<a4n_domain::workflow::WorkflowRunSummary, AppError> {
        self.verify_galgame_project_access(user_id, project_id, ProjectAccessRole::Editor)
            .await?;
        self.cancel_galgame_pipeline_validated(project_id).await
    }

    pub async fn get_galgame_pipeline_status_for_user_validated(
        &self,
        user_id: i64,
        project_id: i64,
    ) -> Result<GalgamePipelineStatusSummary, AppError> {
        self.verify_project_permission(project_id, user_id, ProjectAccessRole::Viewer)
            .await?;
        let (project_result, runs_result) = futures::join!(
            self.project_by_id(project_id),
            self.workflow_run_models(ListWorkflowRunsInput {
                project_id: Some(project_id),
                chapter_id: None,
                chapter_ids: None,
                workflow_kind: Some(GALGAME_PIPELINE_WORKFLOW_KIND.to_string()),
                status: None,
                resumable_only: Some(false),
                limit: Some(1),
            }),
        );
        let project = project_result?
            .ok_or_else(|| AppError::NotFound(format!("项目不存在: {project_id}")))?;
        if project.project_kind != ProjectKind::Galgame.as_str() {
            return Err(AppError::InvalidArgument(format!(
                "项目不是 Galgame 派生项目: {}",
                project.id
            )));
        }
        let run = runs_result?.into_iter().next();
        let checkpoints = match &run {
            Some(run) => self.workflow_checkpoint_summaries(run.id).await?,
            None => Vec::new(),
        };
        Ok(super::read_models::galgame_pipeline_status_summary(
            run,
            checkpoints,
        ))
    }

    pub(super) async fn run_galgame_pipeline_for_user_validated(
        &self,
        user_id: i64,
        input: GalgamePipelineApplicationInput<'_>,
        prompt_renderer: &dyn PromptRenderer,
    ) -> Result<Option<GalgameScriptDetail>, AppError> {
        let GalgamePipelineApplicationInput {
            request: input,
            progress_reporter,
            records,
        } = input;
        self.verify_galgame_project_access(user_id, input.project_id, ProjectAccessRole::Editor)
            .await?;
        validate_galgame_pipeline_stage_range(input.start_from_stage, input.stop_after)?;
        if input.start_from_stage != Some(GalgamePipelineStartStage::AssetGeneration) {
            records
                .ensure_regeneration_safe(user_id, input.project_id)
                .await?;
        }
        let project = self
            .project_by_id(input.project_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("项目不存在: {}", input.project_id)))?;
        if project.project_kind != ProjectKind::Galgame.as_str() {
            return Err(AppError::InvalidArgument(format!(
                "项目不是 Galgame 派生项目: {}",
                project.id
            )));
        }
        let source_snapshot_id =
            project
                .source_snapshot_id
                .ok_or_else(|| AppError::InvalidState {
                    current: "missing_source_snapshot".to_string(),
                    operation: format!("运行 Galgame 项目 {} 管线", project.id),
                })?;
        let root_project_id = project
            .root_project_id
            .ok_or_else(|| AppError::InvalidState {
                current: "missing_root_project".to_string(),
                operation: format!("运行 Galgame 项目 {} 管线", project.id),
            })?;
        let initial_stage = input
            .start_from_stage
            .unwrap_or(GalgamePipelineStartStage::AdaptationPlan);
        let workflow_input = galgame_pipeline_workflow_run_input(
            project.id,
            root_project_id,
            source_snapshot_id,
            initial_stage.key(),
            Some(input.task_id.clone()),
        )
        .map_err(AppError::InvalidArgument)?;
        let workflow_run = if input.resume_from_checkpoint {
            self.begin_or_resume_workflow_run_validated(workflow_input)
                .await?
        } else if should_continue_completed_galgame_run(input.start_from_stage) {
            let previous = self
                .workflow_run_models(ListWorkflowRunsInput {
                    project_id: Some(project.id),
                    chapter_id: None,
                    chapter_ids: None,
                    workflow_kind: Some(GALGAME_PIPELINE_WORKFLOW_KIND.to_string()),
                    status: None,
                    resumable_only: None,
                    limit: Some(1),
                })
                .await?
                .into_iter()
                .next()
                .filter(|run| run.status == WORKFLOW_STATUS_COMPLETED);
            if let Some(previous) = previous {
                self.continue_completed_workflow_run_validated(previous.id, workflow_input)
                    .await?
            } else {
                self.begin_or_resume_workflow_run_validated(workflow_input)
                    .await?
            }
        } else {
            self.begin_or_resume_workflow_run_validated(workflow_input)
                .await?
        };
        let request = GalgamePipelineRunRequest {
            workflow_run_id: workflow_run.id,
            root_project_id,
            source_snapshot_id,
            input,
        };
        let host = GalgamePipelineHost {
            service: self,
            request: &request,
            prompt_renderer,
            progress_reporter: progress_reporter.as_ref(),
        };
        let result = records.run_pipeline(user_id, &request, &host).await;
        self.finalize_workflow_result(workflow_run.id, result, "Galgame 管线")
            .await
    }

    pub async fn cancel_galgame_pipeline_validated(
        &self,
        project_id: i64,
    ) -> Result<a4n_domain::workflow::WorkflowRunSummary, AppError> {
        let (project_result, runs_result) = futures::join!(
            self.project_by_id(project_id),
            self.workflow_run_models(ListWorkflowRunsInput {
                project_id: Some(project_id),
                chapter_id: None,
                chapter_ids: None,
                workflow_kind: Some(GALGAME_PIPELINE_WORKFLOW_KIND.to_string()),
                status: Some(WORKFLOW_STATUS_RUNNING.to_string()),
                resumable_only: Some(false),
                limit: Some(1),
            }),
        );
        let project = project_result?
            .ok_or_else(|| AppError::NotFound(format!("项目不存在: {project_id}")))?;
        if project.project_kind != ProjectKind::Galgame.as_str() {
            return Err(AppError::InvalidArgument(format!(
                "项目不是 Galgame 派生项目: {}",
                project.id
            )));
        }
        let run = runs_result?
            .into_iter()
            .next()
            .ok_or_else(|| AppError::InvalidState {
                current: "no_running_galgame_pipeline".to_string(),
                operation: "取消 Galgame 管线".to_string(),
            })?;
        self.cancel_workflow_run_status_validated(run.id, "用户请求取消 Galgame 管线")
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::{
        GalgamePipelineStartStage as Stage, should_continue_completed_galgame_run,
        validate_galgame_pipeline_stage_range,
    };
    use a4n_api_contract::galgame::GalgamePipelineStopAfter as StopAfter;

    #[test]
    fn rejects_a_start_stage_after_the_requested_stop_stage() {
        assert!(
            validate_galgame_pipeline_stage_range(
                Some(Stage::AssetGeneration),
                Some(StopAfter::Script),
            )
            .is_err()
        );
        assert!(
            validate_galgame_pipeline_stage_range(
                Some(Stage::ScriptAdaptation),
                Some(StopAfter::BranchDesign),
            )
            .is_err()
        );
        assert!(
            validate_galgame_pipeline_stage_range(
                Some(Stage::PersistScript),
                Some(StopAfter::Script),
            )
            .is_ok()
        );
        assert!(validate_galgame_pipeline_stage_range(Some(Stage::AssetGeneration), None,).is_ok());
    }

    #[test]
    fn only_stages_with_upstream_llm_checkpoints_continue_completed_runs() {
        assert!(!should_continue_completed_galgame_run(None));
        assert!(!should_continue_completed_galgame_run(Some(
            Stage::AdaptationPlan
        )));
        assert!(!should_continue_completed_galgame_run(Some(
            Stage::BranchDesign
        )));
        assert!(should_continue_completed_galgame_run(Some(
            Stage::ScriptAdaptation
        )));
        assert!(should_continue_completed_galgame_run(Some(
            Stage::CharacterStaging
        )));
        assert!(should_continue_completed_galgame_run(Some(
            Stage::VisualPlanning
        )));
        assert!(should_continue_completed_galgame_run(Some(
            Stage::PersistScript
        )));
        assert!(!should_continue_completed_galgame_run(Some(
            Stage::AssetGeneration
        )));
    }
}
