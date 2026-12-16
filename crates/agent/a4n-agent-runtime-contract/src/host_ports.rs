//! Agent storage operations that the Host uses while coordinating its own resources.

use crate::{
    AgentHostCommandPayload, AgentWorkerBudgetRequest, AgentWorkerChapterScopeRequest,
    AgentWorkerClaimRequest, AgentWorkerCompletionRequest, AgentWorkerExecutionUpdateRequest,
    AgentWorkerFailureRequest, AgentWorkerMessageRequest, AgentWorkerRecoveryRequest,
    AgentWorkerRunWire, AppError,
};
use a4n_api_contract::agent::RespondAgentEditorInput;
use a4n_worker_contract::WorkerEnvelope;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const AGENT_HOST_STATE_OPERATION: &str = "agent.host.state";

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "operation",
    content = "input",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum AgentHostRequest {
    Claim(AgentWorkerClaimRequest),
    LoadContext(AgentWorkerRunWire),
    AuthorizeCommand(WorkerEnvelope<AgentHostCommandPayload>),
    VerifyChapters(AgentWorkerChapterScopeRequest),
    FailClaim {
        run: AgentWorkerRunWire,
        error: String,
    },
    Fail(AgentWorkerFailureRequest),
    Recover(AgentWorkerRecoveryRequest),
    Complete(AgentWorkerCompletionRequest),
    ClaimEditor {
        user_id: i64,
        input: RespondAgentEditorInput,
    },
    EditorApproval {
        thread_id: i64,
        execution_id: i64,
    },
    EditorBudget(AgentWorkerBudgetRequest),
    UpdateEditorExecution(AgentWorkerExecutionUpdateRequest),
    AppendEditorObservation(AgentWorkerMessageRequest),
    RequeueEditor(AgentWorkerRunWire),
    RecoverEditor {
        run: AgentWorkerRunWire,
        reason: String,
    },
}

impl AgentHostRequest {
    /// Keep only operations that finish already admitted work callable during shutdown.
    pub fn finishes_work(&self) -> bool {
        !matches!(self, Self::Claim(_) | Self::ClaimEditor { .. })
    }
}

#[async_trait::async_trait]
pub trait AgentHostApplicationPort: Send + Sync {
    async fn request(&self, input: AgentHostRequest) -> Result<Value, AppError>;
}
