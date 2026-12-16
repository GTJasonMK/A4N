use crate::AppState;
use a4n_api_contract::{
    agent::AgentScope,
    canvas::{CanvasRunSummary, RunCanvasGraphInput, RunCanvasNodeInput},
    workflow::{GetWorkflowRunInput, WorkflowRunDetailSummary},
};
use a4n_domain::agent::AgentWorkflowOrigin;
use a4n_error::AppError;

pub(crate) async fn run_graph(
    state: &AppState,
    user_id: i64,
    scope: &AgentScope,
    input: RunCanvasGraphInput,
    origin: &AgentWorkflowOrigin,
) -> Result<CanvasRunSummary, AppError> {
    super::super::agent_runtime::ensure_project_scope(scope, input.project_id)?;
    let result = crate::actions::canvas_workflow::run_canvas_graph_with_origin(
        state,
        user_id,
        input,
        Some(origin),
    )
    .await
    .map_err(AppError::InvalidArgument)?;
    ensure_running_workflow(&result)?;
    Ok(result)
}

pub(crate) async fn run_node(
    state: &AppState,
    user_id: i64,
    scope: &AgentScope,
    input: RunCanvasNodeInput,
    origin: &AgentWorkflowOrigin,
) -> Result<CanvasRunSummary, AppError> {
    super::super::agent_runtime::ensure_project_scope(scope, input.project_id)?;
    let result = crate::actions::canvas_workflow::run_canvas_node_with_origin(
        state,
        user_id,
        input,
        Some(origin),
    )
    .await
    .map_err(AppError::InvalidArgument)?;
    ensure_running_workflow(&result)?;
    Ok(result)
}

pub(crate) async fn get_workflow_run(
    state: &AppState,
    user_id: i64,
    scope: &AgentScope,
    input: GetWorkflowRunInput,
) -> Result<WorkflowRunDetailSummary, AppError> {
    let detail =
        crate::actions::task_records::get_workflow_run_detail_for_user(state, user_id, input)
            .await
            .map_err(AppError::InvalidArgument)?;
    if let Some(project_id) = detail.run.project_id.or(detail.run.root_project_id) {
        super::super::agent_runtime::ensure_project_scope(scope, project_id)?;
    } else if scope.project_id.is_some() {
        return Err(AppError::Forbidden(
            "项目域 Canvas Agent 不能读取无项目归属的 Workflow".into(),
        ));
    }
    Ok(detail)
}

fn ensure_running_workflow(result: &CanvasRunSummary) -> Result<(), AppError> {
    if result.status == "running" {
        Ok(())
    } else {
        Err(AppError::InvalidState {
            current: result.status.clone(),
            operation: "启动 Canvas Workflow".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canvas_run_is_an_async_workflow_handle() {
        let running = CanvasRunSummary {
            workflow_run_id: 9,
            project_id: 1,
            graph_id: 2,
            mode: "full_graph".into(),
            status: "running".into(),
            error_message: None,
        };
        assert!(ensure_running_workflow(&running).is_ok());
        let mut fake_completed = running;
        fake_completed.status = "completed".into();
        assert!(ensure_running_workflow(&fake_completed).is_err());
    }
}
