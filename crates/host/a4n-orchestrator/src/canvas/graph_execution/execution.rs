use a4n_api_contract::canvas::CanvasRunSummary;
use a4n_canvas_contract::{
    CanvasGraphExecutionHostPort, CanvasGraphNodeExecutionInput, PreparedCanvasGraphRun,
};

use crate::{
    OrchestratorContext,
    canvas::CanvasNodeRunHandle,
    workflow::{
        WORKFLOW_STATUS_CANCELLED, WORKFLOW_STATUS_COMPLETED, WORKFLOW_STATUS_FAILED,
        WORKFLOW_STATUS_RUNNING,
    },
};

impl OrchestratorContext {
    pub async fn run_prepared_canvas_graph_validated(
        &self,
        prepared: PreparedCanvasGraphRun,
        host_port: &dyn CanvasGraphExecutionHostPort,
    ) -> Result<CanvasRunSummary, String> {
        match self
            .execute_prepared_canvas_graph(&prepared, host_port)
            .await
        {
            Ok(summary) => Ok(summary),
            Err(primary) => {
                let cancellation_reason = self
                    .canvas_workflow_cancellation_reason(prepared.workflow_run_id)
                    .await
                    .map_err(|status_error| {
                        format!("{primary}；画布 workflow 取消状态复验失败: {status_error}")
                    })?;
                if let Some(reason) = cancellation_reason {
                    return Ok(cancelled_canvas_graph_summary(&prepared, reason));
                }
                match self
                    .fail_workflow_run_validated(prepared.workflow_run_id, primary.as_str())
                    .await
                {
                    Ok(failed) => Ok(CanvasRunSummary {
                        workflow_run_id: failed.id,
                        project_id: prepared.project_id,
                        graph_id: prepared.graph_id,
                        mode: prepared.mode,
                        status: failed.status,
                        error_message: Some(primary),
                    }),
                    Err(mark_error) => Err(format!(
                        "{primary}；画布 workflow 失败状态写入失败: {mark_error}"
                    )),
                }
            }
        }
    }

    async fn execute_prepared_canvas_graph(
        &self,
        prepared: &PreparedCanvasGraphRun,
        host_port: &dyn CanvasGraphExecutionHostPort,
    ) -> Result<CanvasRunSummary, String> {
        let shared_run = CanvasNodeRunHandle {
            workflow_run_id: prepared.workflow_run_id,
            finalize_on_success: false,
            graph_version: prepared.graph_version,
        };
        let mut last_summary = None;
        for node in &prepared.runnable_nodes {
            if let Some(reason) = self
                .canvas_workflow_cancellation_reason(prepared.workflow_run_id)
                .await
                .map_err(|error| error.to_string())?
            {
                return Ok(cancelled_canvas_graph_summary(prepared, reason));
            }
            self.require_canvas_run_graph_version(prepared, "画布在工作流运行期间已更改")
                .await?;
            let summary = host_port
                .execute_node(CanvasGraphNodeExecutionInput {
                    kind: node.kind,
                    user_id: prepared.user_id,
                    project_id: prepared.project_id,
                    graph_id: prepared.graph_id,
                    graph_version: prepared.graph_version,
                    node_id: node.id,
                    shared_run: a4n_canvas_contract::CanvasNodeRun {
                        workflow_run_id: shared_run.workflow_run_id,
                        finalize_on_success: shared_run.finalize_on_success,
                        graph_version: prepared.graph_version,
                    },
                    mode: prepared.mode.clone(),
                })
                .await?;
            let should_stop = matches!(
                summary.status.as_str(),
                WORKFLOW_STATUS_FAILED | WORKFLOW_STATUS_RUNNING | WORKFLOW_STATUS_CANCELLED
            );
            last_summary = Some(summary);
            if should_stop {
                break;
            }
        }

        let Some(summary) = last_summary else {
            return Err("画布中没有可执行的操作节点".to_string());
        };
        if let Some(reason) = self
            .canvas_workflow_cancellation_reason(prepared.workflow_run_id)
            .await
            .map_err(|error| error.to_string())?
        {
            return Ok(cancelled_canvas_graph_summary(prepared, reason));
        }
        if summary.status == WORKFLOW_STATUS_COMPLETED {
            self.require_canvas_run_graph_version(prepared, "画布在工作流完成前已更改")
                .await?;
            let completed = self
                .complete_canvas_graph_workflow_validated(prepared.workflow_run_id)
                .await
                .map_err(|error| error.to_string())?;
            return Ok(CanvasRunSummary {
                workflow_run_id: completed.id,
                project_id: prepared.project_id,
                graph_id: prepared.graph_id,
                mode: prepared.mode.clone(),
                status: completed.status,
                error_message: None,
            });
        }
        Ok(summary)
    }

    async fn require_canvas_run_graph_version(
        &self,
        prepared: &PreparedCanvasGraphRun,
        message: &str,
    ) -> Result<(), String> {
        let current = a4n_db::canvas::canvas_graph_version(
            self.database.executor(),
            prepared.project_id,
            prepared.graph_id,
        )
        .await
        .map_err(|error| error.to_string())?;
        if current != prepared.graph_version {
            return Err(format!(
                "{message}: workflow_graph_version={}, current={current}",
                prepared.graph_version
            ));
        }
        Ok(())
    }
}

fn cancelled_canvas_graph_summary(
    prepared: &PreparedCanvasGraphRun,
    reason: String,
) -> CanvasRunSummary {
    prepared.summary(WORKFLOW_STATUS_CANCELLED, Some(reason))
}
