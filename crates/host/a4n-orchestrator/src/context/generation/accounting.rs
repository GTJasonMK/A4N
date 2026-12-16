use a4n_agent_runtime_contract::{
    AgentModelInput, AgentModelPreparation, AgentModelReceipt, AgentModelTask,
};
use a4n_llm_provider_contract::provider::{ChatMessage, ChatRequest, ChatResponse};
use a4n_service_protocol::{GenerationError, GenerationFinishReason};
use sha2::{Digest, Sha256};

use crate::{
    OrchestratorContext,
    generation::{
        events::GenerationEventPublisher,
        generation_finish_reason_text, generation_public_error,
        stream::{
            LlmGenerationOutput, LlmGenerationRequest, execute_llm_generation,
            execute_llm_generation_with_usage, flush_text, generation_usage, provider_usage,
            publish_generation_usage,
        },
    },
};

fn accounting_error(error: impl std::fmt::Display) -> GenerationError {
    generation_public_error("generation_request_invalid", "agent_model", error)
}

impl OrchestratorContext {
    pub(crate) async fn execute_generation_task_llm(
        &self,
        user_id: i64,
        publisher: &dyn GenerationEventPublisher,
        mut input: LlmGenerationRequest<'_>,
    ) -> Result<LlmGenerationOutput, GenerationError> {
        let snapshot = input
            .checkpoint
            .as_ref()
            .ok_or_else(|| accounting_error("生成模型调用缺少任务 checkpoint"))?
            .session
            .snapshot();
        match self
            .generation_task_initiator_package_id(&snapshot.task_id, snapshot.attempt)
            .await
            .map_err(accounting_error)?
            .as_deref()
        {
            None => return execute_llm_generation(self.llm_backend(), publisher, input).await,
            Some("agent") => {}
            Some(package) => return Err(accounting_error(format!("生成任务不支持来源 {package}"))),
        }
        let task = AgentModelTask::Generation {
            task_id: snapshot.task_id,
            attempt: snapshot.attempt,
        };
        let request_json = input.request.snapshot_value().map_err(accounting_error)?;
        let fingerprint = a4n_domain::generation::canonical_json_sha256(&request_json)
            .map_err(accounting_error)?;
        let trace = input
            .request
            .trace_context
            .as_mut()
            .ok_or_else(|| accounting_error("Agent 生成模型请求缺少 trace"))?;
        let call_key = trace
            .call_key
            .clone()
            .ok_or_else(|| accounting_error("Agent 生成模型请求缺少 call_key"))?;
        trace.input_fingerprint_sha256 = Some(fingerprint);
        let agent = self.agent_task_accounting.as_ref();
        let mut preparation = AgentModelInput {
            task: task.clone(),
            call_key,
            request: input.request.snapshot_value().map_err(accounting_error)?,
            max_output_tokens: None,
        };
        let prepared = match agent
            .prepare_model(preparation.clone())
            .await
            .map_err(accounting_error)?
        {
            AgentModelPreparation::Ready(prepared) => prepared,
            AgentModelPreparation::OutputLimitRequired => {
                let config = self
                    .settings
                    .resolve_llm_config(user_id, None)
                    .await
                    .map_err(accounting_error)?;
                preparation.max_output_tokens = Some(
                    usize::try_from(config.max_output_tokens)
                        .ok()
                        .filter(|limit| *limit > 0)
                        .ok_or_else(|| accounting_error("模型输出上限必须大于 0"))?,
                );
                let AgentModelPreparation::Ready(prepared) = agent
                    .prepare_model(preparation)
                    .await
                    .map_err(accounting_error)?
                else {
                    return Err(accounting_error("Agent 模型预算预留未返回持久执行"));
                };
                prepared
            }
        };
        let execution = prepared.execution;
        if input.cancellation.is_cancelled() {
            return Err(generation_public_error(
                "generation_interrupted",
                "agent_model",
                "生成已取消",
            ));
        }
        if execution.status == "succeeded" {
            let response: ChatResponse = serde_json::from_value(
                execution
                    .result_json
                    .ok_or_else(|| accounting_error("Agent 模型缺少持久回执"))?,
            )
            .map_err(accounting_error)?;
            a4n_llm_provider_contract::validate_text_content(&response.message.content)
                .map_err(accounting_error)?;
            if response.finish_reason.as_deref() != Some("stop") {
                return Err(accounting_error("Agent 模型回执缺少有效结束标记"));
            }
            require_usage(prepared.requires_usage, response.usage.is_some())
                .map_err(accounting_error)?;
            let content = response.message.content;
            let previous = snapshot
                .streams
                .iter()
                .find(|stream| stream.stream_id == input.stream_id)
                .map(|stream| stream.text.as_str())
                .unwrap_or_default();
            let mut remaining = content
                .strip_prefix(previous)
                .ok_or_else(|| accounting_error("核心生成文本与 Agent 回执不一致"))?
                .to_string();
            flush_text(publisher, &input.stream_id, &mut remaining).await?;
            let usage = response.usage.map(generation_usage).transpose()?;
            if let Some(usage) = &usage {
                publish_generation_usage(publisher, usage, input.usage_base.as_ref()).await?;
            }
            return Ok(LlmGenerationOutput {
                content_sha256: format!("{:x}", Sha256::digest(content.as_bytes())),
                content,
                usage,
                finish_reason: GenerationFinishReason::Stop,
            });
        }
        if execution.status != "prepared" {
            return Err(accounting_error(
                "Agent 模型上次调用未明确完成，禁止重复派发",
            ));
        }
        input.request = ChatRequest::from_snapshot_value(
            execution
                .arguments_json
                .ok_or_else(|| accounting_error("Agent 模型缺少持久请求"))?,
        )
        .map_err(accounting_error)?;
        agent
            .record_model(AgentModelReceipt {
                task: task.clone(),
                execution_id: execution.id,
                response: None,
                error: None,
            })
            .await
            .map_err(accounting_error)?;
        let mut usage = None;
        let output =
            execute_llm_generation_with_usage(self.llm_backend(), publisher, input, &mut usage)
                .await;
        let response = ChatResponse {
            message: ChatMessage::assistant(
                output
                    .as_ref()
                    .map(|out| out.content.clone())
                    .unwrap_or_default(),
            ),
            usage: usage.as_ref().map(provider_usage).transpose()?,
            finish_reason: output
                .as_ref()
                .ok()
                .map(|out| generation_finish_reason_text(out.finish_reason)),
            reasoning_content: None,
        };
        let validation = output
            .as_ref()
            .map_err(|error| error.message.clone())
            .and_then(|_| require_usage(prepared.requires_usage, response.usage.is_some()));
        agent
            .record_model(AgentModelReceipt {
                task,
                execution_id: execution.id,
                response: Some(serde_json::to_value(response).map_err(accounting_error)?),
                error: validation.as_ref().err().cloned(),
            })
            .await
            .map_err(|error| {
                generation_public_error("generation_persist_failed", "agent_model", error)
            })?;
        let output = output?;
        validation.map_err(accounting_error)?;
        Ok(output)
    }
}

fn require_usage(required: bool, present: bool) -> Result<(), String> {
    if required && !present {
        return Err("Agent 共享 token 预算要求模型返回真实 usage".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
