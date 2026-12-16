use serde::{Deserialize, Serialize};

pub const AGENT_GENERATION_CANCEL_READ_OPERATION: &str = "agent.generation.cancel.read";
pub const AGENT_WORKFLOW_CANCEL_READ_OPERATION: &str = "agent.workflow.cancel.read";
pub const AGENT_EXTERNAL_TASK_WAIT_READ_OPERATION: &str = "agent.external_task_wait.read";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentExternalTaskWaitReadInput {
    pub run_id: i64,
    pub execution_id: i64,
}
