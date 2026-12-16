use super::{AgentExecutionSnapshot, AppError};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const AGENT_WORKFLOW_NODE_OPERATION: &str = "agent.workflow.node";
pub const AGENT_WORKFLOW_BIND_OPERATION: &str = "agent.workflow.bind";
pub const AGENT_MODEL_PREPARE_OPERATION: &str = "agent.model.prepare";
pub const AGENT_MODEL_RECORD_OPERATION: &str = "agent.model.record";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentWorkflowBindInput {
    pub workflow_run_id: i64,
    pub origin: crate::AgentWorkflowOrigin,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentWorkflowNodeInput {
    pub workflow_run_id: i64,
    pub step: String,
    pub status: String,
    pub input: Value,
    pub artifacts: Option<Value>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentModelInput {
    pub task: AgentModelTask,
    pub call_key: String,
    pub request: Value,
    pub max_output_tokens: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentModelExecution {
    pub execution: AgentExecutionSnapshot,
    pub requires_usage: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", content = "value", rename_all = "snake_case")]
pub enum AgentModelPreparation {
    Ready(AgentModelExecution),
    OutputLimitRequired,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentModelReceipt {
    pub task: AgentModelTask,
    pub execution_id: i64,
    pub response: Option<Value>,
    pub error: Option<String>,
}

#[async_trait::async_trait]
pub trait AgentTaskAccountingPort: Send + Sync {
    async fn record_node(&self, input: AgentWorkflowNodeInput) -> Result<(), AppError>;
    async fn prepare_model(
        &self,
        input: AgentModelInput,
    ) -> Result<AgentModelPreparation, AppError>;
    async fn record_model(&self, input: AgentModelReceipt) -> Result<(), AppError>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AgentModelTask {
    Workflow { workflow_run_id: i64 },
    Generation { task_id: String, attempt: u32 },
}
