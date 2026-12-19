use a4n_domain::chapter::ChapterRecord;
use a4n_error::AppError;
use a4n_llm_provider_contract::provider::{ChatRequest, ChatResponse};
use a4n_rag_core::{ChapterRagChunkingMode, RagRecord};
use tokio_util::sync::CancellationToken;

mod progress;
use crate::generation::stream::{map_generation_error_to_app, map_session_error_to_app};
use crate::generation::{events::GenerationEventPublisher, generation_progress};
use a4n_progress::ProgressPhaseKind;
use progress::ModelProgressPublisher;

use super::OrchestratorContext;
use crate::{
    rag::chapter_rag_records_with_provider,
    structured_llm::{ChatJsonStreamInput, StructuredLlmStreamResult},
};

impl OrchestratorContext {
    /// Prepare a Worker-owned model call with the caller's existing project renderer.
    pub async fn prepare_worker_json_call(
        &self,
        user_id: i64,
        renderer: &dyn a4n_api_contract::prompt::PromptRenderPort,
        draft: a4n_llm_context::ContextAwareJsonPromptDraft,
    ) -> Result<ChatRequest, AppError> {
        let trace = &draft.trace_context;
        trace
            .validate_business_trace()
            .map_err(AppError::InvalidArgument)?;
        let project_id = trace
            .project_id
            .ok_or_else(|| AppError::InvalidArgument("Worker 模型请求缺少项目".into()))?;
        if trace.workflow_run_id.is_some() || trace.generation_run_id.is_some() {
            return Err(AppError::InvalidArgument(
                "新 Worker 模型请求不能指定已有运行记录".into(),
            ));
        }
        self.verify_project_permission(
            project_id,
            user_id,
            a4n_domain::collaboration::ProjectAccessRole::Editor,
        )
        .await?;
        let definition = renderer
            .render_request_definition(
                &draft.assembly_call_key,
                &draft.prompt_name,
                &draft.variables,
                Some(project_id),
            )
            .await?;
        draft.into_request(definition)
    }

    pub(crate) async fn validate_llm_response<T>(
        &self,
        request: &ChatRequest,
        response: ChatResponse,
        context: &str,
        cancel_token: Option<&CancellationToken>,
        mut validate: impl FnMut(&str) -> Result<T, AppError>,
    ) -> Result<(ChatResponse, T), AppError> {
        self.validate_llm_response_using(request, response, context, cancel_token, |raw| {
            std::future::ready(validate(raw))
        })
        .await
    }

    pub async fn validate_llm_response_using<T, V>(
        &self,
        request: &ChatRequest,
        response: ChatResponse,
        context: &str,
        cancel_token: Option<&CancellationToken>,
        validate: impl FnMut(&str) -> V,
    ) -> Result<(ChatResponse, T), AppError>
    where
        V: std::future::Future<Output = Result<T, AppError>>,
    {
        let publisher = ModelProgressPublisher::new(self, request, None, false).await?;
        publisher
            .progress(generation_progress(
                "model_output_validation",
                ProgressPhaseKind::Validate,
                "正在校验模型输出",
            ))
            .await
            .map_err(map_session_error_to_app)?;
        crate::structured_llm::correct_llm_response_using(
            request,
            response,
            context,
            cancel_token,
            validate,
            |corrective_request| self.stream_llm_correction(corrective_request, cancel_token),
        )
        .await
    }

    async fn stream_llm_correction(
        &self,
        corrective_request: ChatRequest,
        cancel_token: Option<&CancellationToken>,
    ) -> Result<ChatResponse, AppError> {
        let publisher = ModelProgressPublisher::new(self, &corrective_request, None, true).await?;
        publisher
            .progress(generation_progress(
                "model_output_correction",
                ProgressPhaseKind::Validate,
                "输出未通过校验，正在进行唯一一次纠正",
            ))
            .await
            .map_err(map_session_error_to_app)?;
        let workflow_run_id = corrective_request
            .trace_context
            .as_ref()
            .and_then(|trace| trace.workflow_run_id);
        if let Some(id) = workflow_run_id
            && self.workflow_run_status_record_by_id(id).await?.status
                == a4n_domain::workflow::WORKFLOW_STATUS_CANCELLED
        {
            return Err(AppError::Cancelled);
        }
        let cancellation = cancel_token
            .cloned()
            .or_else(|| publisher.task_cancellation())
            .unwrap_or_default();
        let response = crate::generation::stream::execute_llm_chat_response_with_publisher(
            self.llm.as_ref(),
            corrective_request,
            cancellation,
            &publisher,
        )
        .await?;
        if let Some(id) = workflow_run_id
            && self.workflow_run_status_record_by_id(id).await?.status
                == a4n_domain::workflow::WORKFLOW_STATUS_CANCELLED
        {
            return Err(AppError::Cancelled);
        }
        Ok(response)
    }

    /// 生产 LLM 完整结果入口：只走统一 stream driver，禁止 provider `chat()`。
    pub async fn stream_complete_llm(
        &self,
        request: ChatRequest,
    ) -> Result<ChatResponse, AppError> {
        self.stream_complete_llm_with_sink(request, None, None)
            .await
    }

    pub(crate) async fn stream_complete_llm_with_sink(
        &self,
        request: ChatRequest,
        stream_reporter: Option<&(dyn Fn(&str) + Send + Sync)>,
        cancel_token: Option<&CancellationToken>,
    ) -> Result<ChatResponse, AppError> {
        let publisher = ModelProgressPublisher::new(self, &request, stream_reporter, false).await?;
        let cancellation = cancel_token
            .cloned()
            .or_else(|| publisher.task_cancellation())
            .unwrap_or_default();
        crate::generation::stream::execute_llm_chat_response_with_publisher(
            self.llm.as_ref(),
            request,
            cancellation,
            &publisher,
        )
        .await
    }

    pub(crate) fn llm_model_name(&self) -> String {
        self.llm.model_name().to_string()
    }

    /// 领域 LLM 调用需要的 provider 引用（不暴露字段）。
    pub(crate) fn llm_backend(&self) -> &dyn a4n_llm_provider_contract::provider::LlmProvider {
        self.llm.as_ref()
    }

    /// 结构化里程碑（「进行到哪了」）与原始 delta（「还活着」）取自同一个 token 流，
    /// 调用方可同时获得二者而不重复请求模型。
    pub(crate) async fn chat_json_stream_result_with_sink(
        &self,
        input: ChatJsonStreamInput<'_>,
        mut report_progress: impl FnMut(u32, &str) -> Result<(), AppError> + Send,
        mut on_delta: Option<&mut (dyn FnMut(&str) + Send)>,
    ) -> Result<StructuredLlmStreamResult, AppError> {
        let ChatJsonStreamInput {
            request,
            prompt_name,
            truncated_message,
            structured_progress,
            cancel_token,
        } = input;
        let observer = ModelProgressPublisher::new(self, &request, None, false).await?;
        let mut report = |event: a4n_service_protocol::ProgressEvent| {
            report_progress(event.current.unwrap_or(0) as u32, &event.message)
        };
        let has_delta = on_delta.is_some();
        let mut delta = |text: &str| {
            if let Some(sink) = on_delta.as_deref_mut() {
                sink(text);
            }
            Ok(())
        };
        let output = crate::generation::structured_stream::execute_structured_llm_generation(
            self.llm.as_ref(),
            crate::generation::stream::LlmGenerationRequest {
                request,
                stream_id: "main".into(),
                cancellation: cancel_token
                    .cloned()
                    .or_else(|| observer.task_cancellation())
                    .unwrap_or_default(),
                checkpoint: None,
                usage_base: None,
            },
            structured_progress,
            &mut report,
            has_delta
                .then_some(&mut delta as &mut (dyn FnMut(&str) -> Result<(), AppError> + Send)),
            Some(&observer),
        )
        .await
        .map_err(|error| match error.code.as_str() {
            "llm_output_truncated" => AppError::InvalidArgument(truncated_message.into()),
            "generation_interrupted" => AppError::Cancelled,
            _ => AppError::LlmError(format!("{prompt_name}：{}", error.message)),
        })?;
        Ok(StructuredLlmStreamResult {
            response_content: output.content,
            usage: output
                .usage
                .as_ref()
                .map(crate::generation::stream::provider_usage)
                .transpose()
                .map_err(map_generation_error_to_app)?,
            finish_reason: Some(crate::generation::generation_finish_reason_text(
                output.finish_reason,
            )),
        })
    }

    pub(crate) async fn chapter_rag_records(
        &self,
        chapter: &ChapterRecord,
        mode: ChapterRagChunkingMode,
    ) -> Result<Vec<RagRecord>, String> {
        chapter_rag_records_with_provider(chapter, self.embedding.as_ref(), mode).await
    }
}
