use a4n_domain::project::OptimizationSessionRecord;
use serde_json::Value;

use crate::optimize::agent_loop::executor::AgentLoopGenerationContext;

pub(in crate::optimize) struct ChatAgentLoopInput<'a> {
    pub(in crate::optimize) turn_id: i64,
    pub(in crate::optimize) session: &'a OptimizationSessionRecord,
    pub(in crate::optimize) system_prompt: a4n_domain::prompt::PromptDefinition,
    pub(in crate::optimize) base_user_message: String,
    pub(in crate::optimize) chat_context: Value,
    pub(in crate::optimize) workflow_run_id: i64,
    pub(in crate::optimize) generation: &'a AgentLoopGenerationContext<'a>,
}
