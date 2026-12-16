use super::{AgentWorkflowOrigin, AppError};
use serde::{Deserialize, Serialize};

pub const AGENT_GENERATION_BIND_OPERATION: &str = "agent.generation.bind";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentGenerationBindInput {
    pub origin: AgentWorkflowOrigin,
    pub task_id: String,
    pub attempt: u32,
}

#[async_trait::async_trait]
pub trait AgentGenerationBindingApplicationPort: Send + Sync {
    async fn bind_owned_generation(&self, input: AgentGenerationBindInput) -> Result<(), AppError>;
}
