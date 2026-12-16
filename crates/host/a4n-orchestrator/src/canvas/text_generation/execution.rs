use a4n_api_contract::canvas::CanvasRunSummary;
use a4n_canvas_contract::{
    CanvasNodeTarget, CanvasNodeWorkerPort, CanvasPreviewNodeApplicationInput,
    CanvasTextNodeApplicationInput,
    text_node::{
        ApplyCanvasTextArtifactInput, CanvasTextArtifactAction, CanvasTextNodePreparation,
        PrepareCanvasTextNodeInput, PreparedCanvasTextModel,
    },
};
use a4n_canvas_host_contract::{
    CanvasTextGenerationLlmCall, CanvasTextGenerationLlmPort, CanvasTextNodeApplicationPort,
};
use a4n_domain::collaboration::ProjectAccessRole;
use a4n_error::AppError;
use a4n_llm_provider_contract::provider::{ChatMessage, ChatRequest, ChatResponse, UsageInfo};
use a4n_llm_trace::context_aware_chat_request_trace_json;
use a4n_prompt::rendering::PromptRenderer;
use serde_json::{Value, json};

use crate::{
    OrchestratorContext,
    canvas::{CanvasNodeRunHandle, WORKFLOW_KIND_VIDEO_CANVAS_GRAPH, canvas_node_step_key},
    structured_llm::ensure_checkpoint_parsed_output_matches,
    workflow::{
        self, CompletedLlmCallCheckpoint, CompletedLlmCallCheckpointInput,
        workflow_checkpoint_contract_app_error,
    },
};

impl OrchestratorContext {
    async fn canvas_text_model_preparation(
        &self,
        project_id: i64,
        preview: bool,
    ) -> Result<CanvasTextNodePreparation, AppError> {
        let definition = self
            .render_request_definition(
                "canvas.text_transform",
                "canvas_text_transform",
                &std::collections::HashMap::new(),
                Some(project_id),
            )
            .await
            .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
        Ok(CanvasTextNodePreparation::Model {
            definition: Box::new(definition),
            preview,
        })
    }

    pub(crate) async fn prepare_canvas_text_preview(
        &self,
        input: CanvasPreviewNodeApplicationInput,
        graph_version: i32,
        worker: &dyn CanvasNodeWorkerPort,
    ) -> Result<ChatRequest, AppError> {
        let preparation = self
            .canvas_text_model_preparation(input.project_id, true)
            .await?;
        let prepared = worker
            .prepare_text_node(
                input.user_id,
                PrepareCanvasTextNodeInput {
                    target: CanvasNodeTarget {
                        project_id: input.project_id,
                        graph_id: input.graph_id,
                        node_id: input.node_id,
                    },
                    workflow_run_id: None,
                    expected_graph_version: Some(graph_version),
                    mode: "single_node".into(),
                    preparation,
                },
            )
            .await?;
        let model = prepared
            .model
            .ok_or_else(|| AppError::ConfigError("Canvas Worker 未返回文本模型请求预览".into()))?;
        ChatRequest::from_snapshot_value(model.request)
    }
}

#[async_trait::async_trait]
impl CanvasTextNodeApplicationPort for OrchestratorContext {
    async fn run_text(
        &self,
        input: CanvasTextNodeApplicationInput,
        worker: &dyn CanvasNodeWorkerPort,
        llm_port: Option<&dyn CanvasTextGenerationLlmPort>,
    ) -> Result<CanvasRunSummary, AppError> {
        let preparation = if llm_port.is_some() {
            self.verify_project_permission(
                input.project_id,
                input.user_id,
                ProjectAccessRole::Editor,
            )
            .await?;
            self.canvas_text_model_preparation(input.project_id, false)
                .await?
        } else {
            CanvasTextNodePreparation::Render
        };
        let target = CanvasNodeTarget {
            project_id: input.project_id,
            graph_id: input.graph_id,
            node_id: input.node_id,
        };
        let prepared = worker
            .prepare_text_node(
                input.user_id,
                PrepareCanvasTextNodeInput {
                    target,
                    workflow_run_id: input.shared_run.map(|run| run.workflow_run_id),
                    expected_graph_version: input.shared_run.map(|run| run.graph_version),
                    mode: input.mode.clone(),
                    preparation,
                },
            )
            .await?;
        if prepared.model.is_some() != llm_port.is_some() {
            return Err(AppError::ConfigError(
                "Canvas Worker 返回了不匹配的文本节点准备结果".into(),
            ));
        }
        let step_key = canvas_node_step_key(input.node_id).map_err(AppError::InvalidArgument)?;
        let mut lifecycle = self
            .start_canvas_node_execution(
                input.project_id,
                input.graph_id,
                prepared.graph_version,
                &input.mode,
                step_key,
                prepared.input_json,
                input.shared_run.map(|run| CanvasNodeRunHandle {
                    workflow_run_id: run.workflow_run_id,
                    finalize_on_success: run.finalize_on_success,
                    graph_version: run.graph_version,
                }),
            )
            .await?;
        let publication = ApplyCanvasTextArtifactInput {
            target,
            workflow_run_id: lifecycle.run.workflow_run_id,
            graph_version: lifecycle.run.graph_version,
            node_config: prepared.node_config,
            action: CanvasTextArtifactAction::Publish,
        };
        let result = async {
            if let (Some(model), Some(llm_port)) = (prepared.model, llm_port) {
                let started = worker
                    .apply_text_artifact(
                        input.user_id,
                        ApplyCanvasTextArtifactInput {
                            action: CanvasTextArtifactAction::BeginModel,
                            ..publication.clone()
                        },
                    )
                    .await?;
                lifecycle.generation_spec_id = Some(started.generation_spec_id);
                self.execute_canvas_llm_text_call(
                    &input,
                    model,
                    lifecycle.run.workflow_run_id,
                    &lifecycle.step_key,
                    llm_port,
                )
                .await?;
            }
            let published = worker
                .apply_text_artifact(input.user_id, publication)
                .await?;
            lifecycle.generation_spec_id = Some(published.generation_spec_id);
            let artifacts = published.artifacts.ok_or_else(|| {
                AppError::ConfigError("Canvas Worker 未返回已发布的文本节点产物".into())
            })?;
            self.finish_canvas_node_with_artifacts(&lifecycle, artifacts)
                .await
        }
        .await;

        match result {
            Ok(summary) => Ok(summary),
            Err(error) => self.finish_canvas_node_error(lifecycle, error).await,
        }
    }
}

impl OrchestratorContext {
    async fn execute_canvas_llm_text_call(
        &self,
        input: &CanvasTextNodeApplicationInput,
        model: PreparedCanvasTextModel,
        workflow_run_id: i64,
        step_key: &str,
        llm_port: &dyn CanvasTextGenerationLlmPort,
    ) -> Result<(), AppError> {
        let mut request = ChatRequest::from_snapshot_value(model.request)?;
        let trace = request
            .trace_context
            .as_mut()
            .filter(|trace| {
                trace.project_id == Some(input.project_id)
                    && trace.root_project_id == Some(input.project_id)
                    && trace.workflow == WORKFLOW_KIND_VIDEO_CANVAS_GRAPH
                    && trace.step_key == step_key
                    && trace.workflow_run_id.is_none_or(|id| id == workflow_run_id)
            })
            .ok_or_else(|| {
                AppError::ConfigError("Canvas Worker 返回的模型请求范围不一致".into())
            })?;
        trace.workflow_run_id = Some(workflow_run_id);
        let call_key = format!("{step_key}:llm_transform");
        let call_order = i32::try_from(input.node_id).map_err(|_| {
            AppError::InvalidArgument(format!(
                "画布节点 ID 超出调用级 checkpoint 顺序范围: {}",
                input.node_id
            ))
        })?;
        let request_json = context_aware_chat_request_trace_json(&request).map_err(|error| {
            AppError::InvalidArgument(format!("LlmTextNode 请求序列化失败: {error}"))
        })?;
        let input_fingerprint_json = json!({
            "workflow": WORKFLOW_KIND_VIDEO_CANVAS_GRAPH,
            "call_kind": "canvas_llm_transform",
            "project_id": input.project_id,
            "graph_id": input.graph_id,
            "node_id": input.node_id,
            "mode": input.mode,
            "request": request_json,
        });
        let input_fingerprint_sha256 =
            workflow::llm_call_checkpoint_fingerprint_sha256(&input_fingerprint_json)
                .map_err(workflow_checkpoint_contract_app_error)?;
        if let Some(trace_context) = request.trace_context.as_mut() {
            trace_context.call_key = Some(call_key.clone());
            trace_context.input_fingerprint_sha256 = Some(input_fingerprint_sha256);
        }

        let agent = self.canvas_agent(workflow_run_id).await?;
        let (model_execution, requires_usage) = if let Some(agent) = agent {
            use a4n_agent_runtime_contract::{AgentModelInput, AgentModelPreparation};
            let mut preparation = AgentModelInput {
                task: a4n_agent_runtime_contract::AgentModelTask::Workflow { workflow_run_id },
                call_key: call_key.clone(),
                request: request.snapshot_value()?,
                max_output_tokens: None,
            };
            let prepared = match agent.prepare_model(preparation.clone()).await? {
                AgentModelPreparation::Ready(prepared) => prepared,
                AgentModelPreparation::OutputLimitRequired => {
                    preparation.max_output_tokens =
                        Some(llm_port.max_output_tokens(model.config_id).await?);
                    let AgentModelPreparation::Ready(prepared) =
                        agent.prepare_model(preparation).await?
                    else {
                        return Err(AppError::InvalidArgument(
                            "Canvas Agent 预算预留未返回持久执行".into(),
                        ));
                    };
                    prepared
                }
            };
            request =
                ChatRequest::from_snapshot_value(
                    prepared.execution.arguments_json.clone().ok_or_else(|| {
                        AppError::InvalidArgument("Canvas 模型缺少持久请求".into())
                    })?,
                )?;
            (Some(prepared.execution), prepared.requires_usage)
        } else {
            (None, false)
        };
        if let Some(checkpoint) = self
            .load_completed_llm_call_checkpoint(workflow_run_id, &call_key, &input_fingerprint_json)
            .await?
        {
            if let Some(execution) = &model_execution {
                let response = ChatResponse {
                    message: ChatMessage::assistant(checkpoint.response_content.clone()),
                    usage: checkpoint
                        .usage
                        .clone()
                        .map(serde_json::from_value)
                        .transpose()?,
                    finish_reason: checkpoint.finish_reason.clone(),
                    reasoning_content: None,
                };
                if execution.status != "succeeded"
                    || execution.result_json.as_ref() != Some(&serde_json::to_value(response)?)
                {
                    return Err(AppError::InvalidArgument(
                        "Canvas checkpoint 与 Agent 模型回执不一致".into(),
                    ));
                }
            }
            let output = validate_restored_canvas_llm_text_checkpoint(
                &checkpoint.parsed_output,
                &checkpoint.response_content,
                checkpoint.usage,
                checkpoint.finish_reason,
                &call_key,
            )
            .and_then(|(_, usage)| validate_canvas_llm_usage(usage.is_some(), requires_usage));
            return self
                .validate_llm_call_output(
                    workflow_run_id,
                    &call_key,
                    &input_fingerprint_json,
                    output,
                )
                .await;
        }

        let restored = model_execution
            .as_ref()
            .filter(|e| e.status == "succeeded")
            .map(|e| {
                serde_json::from_value::<ChatResponse>(
                    e.result_json
                        .clone()
                        .ok_or_else(|| AppError::InvalidArgument("Canvas 模型缺少回执".into()))?,
                )
                .map_err(AppError::from)
            })
            .transpose()?;
        let replayed = restored.is_some();
        let response = if let Some(response) = restored {
            Ok(response)
        } else {
            if let (Some(agent), Some(execution)) = (agent, &model_execution) {
                if execution.status != "prepared" {
                    return Err(AppError::InvalidArgument(
                        "Canvas 模型上次调用结果不明，禁止重复派发".into(),
                    ));
                }
                agent
                    .record_model(a4n_agent_runtime_contract::AgentModelReceipt {
                        task: a4n_agent_runtime_contract::AgentModelTask::Workflow {
                            workflow_run_id,
                        },
                        execution_id: execution.id,
                        response: None,
                        error: None,
                    })
                    .await?;
            }
            llm_port
                .stream_complete(CanvasTextGenerationLlmCall {
                    project_id: input.project_id,
                    workflow_run_id,
                    config_id: model.config_id,
                    request,
                })
                .await
                .map_err(map_canvas_llm_error)
        };
        let response_json = response
            .as_ref()
            .ok()
            .map(serde_json::to_value)
            .transpose()?;
        let validated = response.and_then(|response| {
            validate_canvas_llm_usage(response.usage.is_some(), requires_usage)?;
            let text = validate_canvas_llm_text_content(
                &response.message.content,
                response.finish_reason.as_deref(),
            )?;
            Ok((response, text))
        });
        if let (Some(agent), Some(execution)) = (agent, &model_execution)
            && !replayed
        {
            agent
                .record_model(a4n_agent_runtime_contract::AgentModelReceipt {
                    task: a4n_agent_runtime_contract::AgentModelTask::Workflow { workflow_run_id },
                    execution_id: execution.id,
                    response: response_json,
                    error: validated.as_ref().err().map(ToString::to_string),
                })
                .await?;
        }
        let (response, transformed_text) = validated?;
        let usage_json = response
            .usage
            .as_ref()
            .map(serde_json::to_value)
            .transpose()?;
        self.save_completed_llm_call_checkpoint(CompletedLlmCallCheckpointInput {
            workflow_run_id,
            call_key,
            call_order,
            input_fingerprint_json,
            checkpoint: CompletedLlmCallCheckpoint {
                parsed_output: json!({"text": transformed_text}),
                response_content: response.message.content,
                usage: usage_json,
                finish_reason: response.finish_reason.clone(),
                artifacts_json: None,
            },
        })
        .await?;
        Ok(())
    }
}

pub(super) fn map_canvas_llm_error(error: AppError) -> AppError {
    match error {
        AppError::Cancelled => AppError::Cancelled,
        error => AppError::LlmError(format!("LlmTextNode 调用 LLM 失败: {error}")),
    }
}

fn validate_canvas_llm_usage(has_usage: bool, required: bool) -> Result<(), AppError> {
    if required && !has_usage {
        return Err(AppError::InvalidArgument(
            "Canvas 模型缺少 usage，无法核实 Agent token 预算".into(),
        ));
    }
    Ok(())
}

fn validate_canvas_llm_text_content(
    content: &str,
    finish_reason: Option<&str>,
) -> Result<String, AppError> {
    a4n_llm_provider_contract::validate_finish_reason(finish_reason)?;
    let content = content.trim();
    if content.is_empty() {
        return Err(AppError::InvalidArgument("LlmTextNode 返回空文本".into()));
    }
    Ok(content.to_string())
}

#[test]
fn model_contract_matrix_canvas_text_boundary() {
    for (scenario, content, finish, expected) in [
        ("valid", "镜头推向门内。", Some("stop"), true),
        ("empty", " \n", Some("stop"), false),
        ("missing-finish", "正文", None, false),
        ("truncated", "正文", Some("length"), false),
        ("refusal", "正文", Some("content_filter"), false),
    ] {
        a4n_test_support::model_contract::assert_case(
            "canvas_text_generation",
            "runtime-text",
            "output",
            scenario,
            json!(expected),
            json!(validate_canvas_llm_text_content(content, finish).is_ok()),
            json!({"validator":"validate_canvas_llm_text_content"}),
        );
    }
}

fn validate_restored_canvas_llm_text_checkpoint(
    parsed_output: &Value,
    response_content: &str,
    usage: Option<Value>,
    finish_reason: Option<String>,
    call_key: &str,
) -> Result<(String, Option<UsageInfo>), AppError> {
    let parsed_text = parsed_output
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            AppError::InvalidArgument(format!("{call_key}.parsed_output.text 必须是字符串"))
        })?;
    let transformed_text =
        validate_canvas_llm_text_content(response_content, finish_reason.as_deref())?;
    ensure_checkpoint_parsed_output_matches(
        parsed_text,
        transformed_text.as_str(),
        &format!("画布文本生成 {call_key}"),
    )?;
    let usage = usage
        .map(serde_json::from_value)
        .transpose()
        .map_err(|error| {
            AppError::InvalidArgument(format!("{call_key}.usage 反序列化失败: {error}"))
        })?;
    Ok((transformed_text, usage))
}

#[cfg(test)]
pub(super) fn validate_restored_checkpoint_for_test(
    parsed_output: Value,
    response_content: &str,
    call_key: &str,
) -> Result<String, AppError> {
    validate_restored_canvas_llm_text_checkpoint(
        &parsed_output,
        response_content,
        None,
        Some("stop".into()),
        call_key,
    )
    .map(|(text, _)| text)
}

#[cfg(test)]
mod tests {
    use super::validate_canvas_llm_text_content;

    #[test]
    fn text_call_requires_a_successful_finish_reason() {
        for reason in [
            None,
            Some("length"),
            Some("content_filter"),
            Some("unknown"),
        ] {
            assert!(validate_canvas_llm_text_content("有文本也不代表调用成功", reason).is_err());
        }
        assert_eq!(
            validate_canvas_llm_text_content(" 完成 ", Some("stop")).unwrap(),
            "完成"
        );
    }
}
