use super::{AgentApplication, agent_db_error_to_app};
use a4n_agent_runtime_contract::{AgentGenerationBindInput, AgentGenerationBindingApplicationPort};
use a4n_db::agent::AgentDbError;
use a4n_error::AppError;

#[cfg(test)]
mod tests;

#[async_trait::async_trait]
impl AgentGenerationBindingApplicationPort for AgentApplication {
    async fn bind_owned_generation(&self, input: AgentGenerationBindInput) -> Result<(), AppError> {
        a4n_db::agent::bind_owned_generation(self.executor(), &input.origin, &input.task_id, input.attempt, |execution, task| {
            let args = execution.arguments_json.as_ref().and_then(|value| value.get("input"))
                .ok_or_else(|| AgentDbError::InvalidArgument("Agent 生成启动缺少原参数".into()))?.clone();
            let (project_id, request_id, retry_of, kind, fingerprint) = match execution.tool_name.as_deref() {
                Some("start_image_generation") => {
                    let input: a4n_api_contract::image_generation::StartImageGenerationInput = serde_json::from_value(args)
                        .map_err(|error| AgentDbError::InvalidArgument(error.to_string()))?;
                    (input.project_id, input.meta.start_request_id.clone(), input.meta.retry_of_task_id.clone(), "image_generation", input.input_fingerprint_json())
                },
                Some("start_visual_plan_prompt_generation") => {
                    let input: a4n_api_contract::chapter_visual_plan::StartVisualPlanPromptGenerationInput = serde_json::from_value(args)
                        .map_err(|error| AgentDbError::InvalidArgument(error.to_string()))?;
                    (input.project_id, input.meta.start_request_id.clone(), input.meta.retry_of_task_id.clone(), "llm_call", input.input_fingerprint_json())
                },
                _ => return Err(AgentDbError::InvalidArgument("该 Agent 工具不能拥有生成任务".into())),
            };
            let fingerprint = a4n_domain::generation::canonical_json_sha256(&fingerprint)
                .map_err(|error| AgentDbError::InvalidArgument(error.to_string()))?;
            if task.project_id != Some(project_id) || task.task_kind != kind || task.retry_of_task_id != retry_of
                || task.input_fingerprint_sha256 != fingerprint {
                return Err(AgentDbError::Conflict("生成任务与已批准的原始输入不一致".into()));
            }
            Ok(request_id)
        }).await.map_err(agent_db_error_to_app)
    }
}
