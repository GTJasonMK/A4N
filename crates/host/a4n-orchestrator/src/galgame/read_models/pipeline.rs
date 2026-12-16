use a4n_api_contract::galgame::{
    GalgamePipelineStatusSummary, GalgameWorkflowCheckpointSummary, GalgameWorkflowRunSummary,
};
use a4n_domain::workflow::{WorkflowCheckpointSummary, WorkflowRunSummary};

pub(in crate::galgame) fn galgame_pipeline_status_summary(
    run: Option<WorkflowRunSummary>,
    checkpoints: Vec<WorkflowCheckpointSummary>,
) -> GalgamePipelineStatusSummary {
    GalgamePipelineStatusSummary {
        run: run.map(|run| GalgameWorkflowRunSummary {
            id: run.id,
            status: run.status,
            mode: run.mode,
            current_step_key: run.current_step_key,
            progress_json: run.progress_json,
            active_task_id: run.active_task_id,
            can_resume: run.can_resume,
            resume_block_reason: run.resume_block_reason,
            error_message: run.error_message,
            created_at: run.created_at,
            updated_at: run.updated_at,
            completed_at: run.completed_at,
        }),
        checkpoints: checkpoints
            .into_iter()
            .map(|checkpoint| GalgameWorkflowCheckpointSummary {
                id: checkpoint.id,
                step_key: checkpoint.step_key,
                step_order: checkpoint.step_order,
                status: checkpoint.status,
                checkpoint_json: checkpoint.checkpoint_json,
                artifacts_json: checkpoint.artifacts_json,
                error_message: checkpoint.error_message,
                created_at: checkpoint.created_at,
                updated_at: checkpoint.updated_at,
                completed_at: checkpoint.completed_at,
            })
            .collect(),
    }
}
