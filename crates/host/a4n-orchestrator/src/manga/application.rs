use crate::generation::events::GenerationEventPublisher;
use a4n_api_contract::generation_tasks::{
    GenerationTaskHandle, GenerationTaskStart, GenerationTaskStartError,
};
use a4n_api_contract::manga::{
    MangaGenerationEvent, MangaModelCall, MangaModelOutput, MangaModelOutputValidator,
    MangaPagePromptSummary, MangaPipelineArtifactStage, MangaPipelineGenerationHost,
    MangaPipelinePageImageGenerator, MangaPipelineRunInput, MangaPipelineStageInput,
    MangaPipelineStartInput, MangaPipelineWorkerPort, MangaRecordApplicationPort,
    OptimizeMangaPromptInput, PreparedMangaPipelineRun,
};
use a4n_db::workflow::{CompletedLlmCallCheckpoint, CompletedLlmCallCheckpointInput};
use a4n_error::AppError;
use a4n_llm_provider_contract::provider::ChatResponse;
use a4n_prompt::rendering::PromptRenderer;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::OrchestratorContext;

impl OrchestratorContext {
    async fn run_manga_pipeline_worker(
        &self,
        user_id: i64,
        prepared: PreparedMangaPipelineRun,
        task_id: &str,
        renderer: &dyn PromptRenderer,
        worker: &dyn MangaPipelineWorkerPort,
        host: &dyn MangaPipelineGenerationHost,
    ) -> Result<(i64, Vec<(i64, i32, Option<i64>)>), AppError> {
        let PreparedMangaPipelineRun {
            input,
            chapter_id,
            source_fingerprint,
        } = prepared;
        if !input.resume_from_checkpoint
            && let Some(stage) = input.run_stage
            && stage != MangaPipelineArtifactStage::ReferenceBindings
        {
            worker
                .check_new_stage(
                    user_id,
                    MangaPipelineStageInput {
                        project_id: input.project_id,
                        chapter_id,
                        stage,
                        page_number: input.page_number,
                    },
                )
                .await?;
        }
        let (workflow, restore_from_checkpoint) = self
            .begin_manga_pipeline_workflow_validated(
                input.project_id,
                chapter_id,
                source_fingerprint,
                task_id.to_string(),
                input.resume_from_checkpoint,
            )
            .await?;
        let result = worker
            .generate(
                user_id,
                MangaPipelineRunInput {
                    project_id: input.project_id,
                    chapter_id,
                    chapter_number: input.chapter_number,
                    page_number: input.page_number,
                    workflow_run_id: workflow.id,
                    task_id: task_id.into(),
                    resume_from_checkpoint: restore_from_checkpoint,
                    stop_after: input.stop_after,
                    run_stage: input.run_stage,
                    image_size: input.image_size,
                },
                renderer,
                host,
            )
            .await;
        self.finalize_workflow_result(workflow.id, result, "漫画流水线")
            .await
            .map(|rows| (workflow.id, rows))
    }

    pub(super) async fn validate_and_checkpoint_manga_model(
        &self,
        workflow_run_id: i64,
        call: MangaModelCall,
        initial: ChatResponse,
        validator: &dyn MangaModelOutputValidator,
        cancellation: Option<&CancellationToken>,
    ) -> Result<MangaModelOutput, AppError> {
        let (response, parsed_output) = self
            .validate_llm_response_using(
                &call.request,
                initial,
                &call.prompt_name,
                cancellation,
                |raw| {
                    let raw = raw.to_owned();
                    async move { validator.validate(&raw).await }
                },
            )
            .await?;
        let response_text = response.message.content;
        self.save_completed_llm_call_checkpoint(CompletedLlmCallCheckpointInput {
            workflow_run_id,
            call_key: call.call_key,
            call_order: call.call_order,
            input_fingerprint_json: call.input_fingerprint,
            checkpoint: CompletedLlmCallCheckpoint {
                parsed_output,
                response_content: response_text.clone(),
                usage: response
                    .usage
                    .as_ref()
                    .map(serde_json::to_value)
                    .transpose()?,
                finish_reason: response.finish_reason,
                artifacts_json: None,
            },
        })
        .await?;
        Ok(MangaModelOutput {
            response_text,
            usage: response.usage,
        })
    }
}

#[async_trait::async_trait]
impl a4n_api_contract::manga::MangaPipelineExecutionApplicationPort for OrchestratorContext {
    async fn optimize_prompt(
        &self,
        user_id: i64,
        input: OptimizeMangaPromptInput,
        prompt_renderer: &dyn a4n_api_contract::prompt::PromptRenderPort,
        records: &dyn MangaRecordApplicationPort,
    ) -> Result<MangaPagePromptSummary, AppError> {
        self.optimize_manga_record_prompt(user_id, input, prompt_renderer, records)
            .await
    }

    async fn start_task(
        &self,
        user_id: i64,
        input: MangaPipelineStartInput,
        worker: &dyn MangaPipelineWorkerPort,
    ) -> Result<(GenerationTaskStart, PreparedMangaPipelineRun), GenerationTaskStartError> {
        self.start_manga_pipeline_task(user_id, input, worker)
            .await
            .map_err(crate::GenerationTaskAccessError::into_start_error)
    }

    async fn run_task(
        &self,
        user_id: i64,
        prepared: PreparedMangaPipelineRun,
        handle: a4n_api_contract::generation_tasks::GenerationTaskHandle,
        prompt_renderer: &dyn a4n_api_contract::prompt::PromptRenderPort,
        page_image_generator: &dyn a4n_api_contract::manga::MangaPipelinePageImageGenerator,
        worker: &dyn MangaPipelineWorkerPort,
    ) -> Result<(), String> {
        self.run_manga_pipeline_generation_task(
            user_id,
            prepared,
            handle,
            prompt_renderer,
            page_image_generator,
            worker,
        )
        .await
    }
}

impl OrchestratorContext {
    pub async fn run_manga_pipeline_generation_task(
        &self,
        user_id: i64,
        prepared: PreparedMangaPipelineRun,
        handle: GenerationTaskHandle,
        prompt_renderer: &dyn a4n_api_contract::prompt::PromptRenderPort,
        page_image_generator: &dyn a4n_api_contract::manga::MangaPipelinePageImageGenerator,
        worker: &dyn MangaPipelineWorkerPort,
    ) -> Result<(), String> {
        let Some(execution) = self
            .acquire_generation_task_execution(&handle)
            .await
            .map_err(|error| error.to_string())?
        else {
            return Ok(());
        };
        let cancel_token = execution.permit.cancellation_token();
        let publisher = execution.publisher.clone();
        let (sender, mut receiver) = mpsc::unbounded_channel::<MangaGenerationEvent>();
        let event_worker = tokio::spawn(async move {
            while let Some(event) = receiver.recv().await {
                match event {
                    MangaGenerationEvent::Progress(event) => publisher
                        .progress(event)
                        .await
                        .map_err(|error| error.to_string())?,
                    MangaGenerationEvent::Text { stream_id, delta } => publisher
                        .text_delta(&stream_id, &delta)
                        .await
                        .map_err(|error| error.to_string())?,
                }
            }
            Ok::<(), String>(())
        });
        let host = MangaTaskHost {
            service: self,
            events: sender,
            cancel_token: &cancel_token,
            page_image_generator,
        };
        let page_number = prepared.input.page_number;
        let result = self
            .run_manga_pipeline_worker(
                user_id,
                prepared,
                &handle.task_id,
                prompt_renderer,
                worker,
                &host,
            )
            .await;
        drop(host);
        let event_result = event_worker
            .await
            .map_err(|error| format!("漫画 generation event publisher 异常退出: {error}"))?;
        if let Err(error) = event_result {
            return Err(execution
                .fail(crate::generation::generation_public_error(
                    "generation_event_invalid",
                    "manga_pipeline",
                    error,
                ))
                .await);
        }
        match result {
            Ok((workflow_run_id, rows)) => {
                let result_ref =
                    crate::generation::generation_result_ref("manga_pages", workflow_run_id, &rows)
                        .map_err(|error| error.to_string())?;
                execution
                    .complete_with_result(
                        "manga_pipeline",
                        result_ref,
                        page_number.map_or_else(
                            || format!("漫画页面流水线完成，共 {} 页", rows.len()),
                            |page_number| format!("漫画第 {page_number} 页流水线已完成"),
                        ),
                        Vec::new(),
                        None,
                    )
                    .await
            }
            Err(error) => Err(execution
                .fail(crate::generation::generation_public_error(
                    "provider_job_failed",
                    "manga_pipeline",
                    error.to_string(),
                ))
                .await),
        }
    }
}

struct MangaTaskHost<'a> {
    service: &'a OrchestratorContext,
    events: mpsc::UnboundedSender<MangaGenerationEvent>,
    cancel_token: &'a CancellationToken,
    page_image_generator: &'a dyn MangaPipelinePageImageGenerator,
}

#[async_trait::async_trait]
impl MangaPipelineGenerationHost for MangaTaskHost<'_> {
    fn cancel_token(&self) -> &CancellationToken {
        self.cancel_token
    }

    fn publish(&self, event: MangaGenerationEvent) -> Result<(), AppError> {
        self.events
            .send(event)
            .map_err(|_| AppError::ConfigError("漫画 Generation Task 事件通道已关闭".into()))
    }

    async fn run_model(
        &self,
        scope: &MangaPipelineRunInput,
        call: MangaModelCall,
        validator: &dyn MangaModelOutputValidator,
        on_delta: &(dyn for<'a> Fn(&'a str) + Send + Sync),
    ) -> Result<MangaModelOutput, AppError> {
        if self.cancel_token.is_cancelled() {
            return Err(AppError::Cancelled);
        }
        let cancellation = Some(self.cancel_token);
        let initial = self
            .service
            .stream_complete_llm_with_sink(call.request.clone(), Some(on_delta), cancellation)
            .await?;
        if a4n_llm_provider_contract::provider::is_truncated_finish_reason(
            initial.finish_reason.as_deref(),
        ) {
            return Err(AppError::InvalidArgument(format!(
                "{} 输出达到模型当前 max_tokens 上限，未形成完整 JSON；请减少本次输入规模或提高模型配置的最大输出后重试。",
                call.prompt_name,
            )));
        }
        self.service
            .validate_and_checkpoint_manga_model(
                scope.workflow_run_id,
                call,
                initial,
                validator,
                cancellation,
            )
            .await
    }

    fn image_generator(&self) -> &dyn MangaPipelinePageImageGenerator {
        self.page_image_generator
    }
}
