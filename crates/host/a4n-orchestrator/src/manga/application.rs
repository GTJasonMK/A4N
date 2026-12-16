use crate::generation::events::GenerationEventPublisher;
use a4n_api_contract::generation_tasks::{
    GenerationTaskHandle, GenerationTaskStart, GenerationTaskStartError,
};
use a4n_api_contract::manga::{
    MangaGenerationEvent, MangaModelCall, MangaModelOutput, MangaModelOutputValidator,
    MangaPagePromptSummary, MangaPipelineArtifactStage, MangaPipelineGenerationHost,
    MangaPipelinePageImageGenerator, MangaPipelineRunInput, MangaPipelineStartInput,
    MangaPipelineWorkerPort, MangaRecordApplicationPort, OptimizeMangaPromptInput,
    PreparedMangaPipelineRun, SaveMangaPipelineArtifactInput,
};
use a4n_db::workflow::{CompletedLlmCallCheckpoint, CompletedLlmCallCheckpointInput};
use a4n_domain::manga::MangaPagePromptRecord;
use a4n_error::AppError;
use a4n_prompt::rendering::PromptRenderer;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::MangaPromptOptimizationInput;
use crate::OrchestratorContext;
use a4n_domain::collaboration::ProjectAccessRole;
use a4n_manga_core::manga_page_prompt_summary;

async fn manga_page_prompt_summary_with_stale_stages(
    context: &OrchestratorContext,
    prompt: &MangaPagePromptRecord,
) -> Result<MangaPagePromptSummary, AppError> {
    let mut summary = manga_page_prompt_summary(prompt).map_err(AppError::InvalidArgument)?;
    let artifacts = context
        .manga_pipeline_artifacts_by_chapter(prompt.project_id, prompt.chapter_id)
        .await?;
    summary.stale_stages =
        a4n_manga_core::manga_page_prompt_stale_stages(prompt.id, prompt.page_number, &artifacts)
            .map_err(AppError::InvalidArgument)?;
    Ok(summary)
}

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
        if !input.resume_from_checkpoint {
            self.ensure_manga_requested_stage_output_absent(
                input.project_id,
                chapter_id,
                input.run_stage,
                input.page_number,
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

    pub async fn optimize_manga_prompt_record_validated(
        &self,
        user_id: i64,
        input: OptimizeMangaPromptInput,
        prompt_renderer: &dyn PromptRenderer,
        records: &dyn MangaRecordApplicationPort,
    ) -> Result<MangaPagePromptRecord, AppError> {
        let page_prompt = self.required_manga_page_prompt(input.prompt_id).await?;
        self.verify_manga_permission(user_id, page_prompt.project_id, ProjectAccessRole::Editor)
            .await?;
        self.ensure_manga_pipeline_not_running(
            page_prompt.project_id,
            page_prompt.chapter_id,
            "优化整页漫画提示词",
        )
        .await?;
        if input.expected_updated_at.trim() != page_prompt.updated_at.to_string() {
            return Err(AppError::InvalidArgument(
                "漫画提示词已被其他操作修改，请刷新后重试".to_string(),
            ));
        }
        let prompt_id = page_prompt.id;
        let expected_updated_at = input.expected_updated_at.clone();
        let optimized = self
            .optimize_manga_prompt_validated(
                MangaPromptOptimizationInput {
                    page_prompt,
                    instruction: input.instruction.clone(),
                    expected_updated_at: expected_updated_at.clone(),
                },
                prompt_renderer,
            )
            .await?;
        records
            .save_artifact(
                user_id,
                SaveMangaPipelineArtifactInput::drawing_prompt(
                    &optimized,
                    optimized.image_prompt.clone(),
                    expected_updated_at,
                )?,
            )
            .await?;
        self.required_manga_page_prompt(prompt_id).await
    }

    async fn required_manga_page_prompt(
        &self,
        prompt_id: i64,
    ) -> Result<MangaPagePromptRecord, AppError> {
        if prompt_id <= 0 {
            return Err(AppError::InvalidArgument(
                "漫画提示词 ID 必须大于 0".to_string(),
            ));
        }
        let page_prompt = self
            .manga_page_prompt_by_id(prompt_id)
            .await?
            .ok_or_else(|| AppError::NotFound("整页漫画提示词不存在".to_string()))?;
        Ok(page_prompt)
    }

    async fn verify_manga_permission(
        &self,
        user_id: i64,
        project_id: i64,
        required: ProjectAccessRole,
    ) -> Result<(), AppError> {
        self.verify_project_or_derived_family_access_for_role_validated(
            user_id, project_id, required,
        )
        .await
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
        let prompt = self
            .optimize_manga_prompt_record_validated(user_id, input, prompt_renderer, records)
            .await?;
        manga_page_prompt_summary_with_stale_stages(self, &prompt).await
    }

    async fn start_task(
        &self,
        user_id: i64,
        input: MangaPipelineStartInput,
    ) -> Result<(GenerationTaskStart, PreparedMangaPipelineRun), GenerationTaskStartError> {
        self.start_manga_pipeline_task(user_id, input)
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
    async fn ensure_manga_requested_stage_output_absent(
        &self,
        project_id: i64,
        chapter_id: i64,
        run_stage: Option<MangaPipelineArtifactStage>,
        page_number: Option<u32>,
    ) -> Result<(), AppError> {
        let Some(stage) = run_stage else {
            return Ok(());
        };
        if stage == MangaPipelineArtifactStage::ReferenceBindings {
            return Ok(());
        }
        if self
            .manga_pipeline_artifact(project_id, chapter_id, stage, page_number)
            .await?
            .is_some()
        {
            return Err(super::record_errors::manga_stage_output_exists_error(
                stage,
                page_number,
            ));
        }
        if stage == MangaPipelineArtifactStage::Image {
            let page = page_number
                .ok_or_else(|| AppError::InvalidArgument("页级漫画步骤必须指定页码".into()))?;
            if self
                .manga_page_prompt_for_image_generation(project_id, chapter_id, page as i32)
                .await?
                .is_some_and(|prompt| prompt.generated_image_id.is_some())
            {
                return Err(AppError::InvalidState {
                    current: "manga_page_image_exists".into(),
                    operation: format!("第 {page} 页已有成图，请先删除后再生成"),
                });
            }
        }
        Ok(())
    }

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
        let request = call.request;
        let cancellation = Some(self.cancel_token);
        let initial = self
            .service
            .stream_complete_llm_with_sink(request.clone(), Some(on_delta), cancellation)
            .await?;
        if a4n_llm_provider_contract::provider::is_truncated_finish_reason(
            initial.finish_reason.as_deref(),
        ) {
            return Err(AppError::InvalidArgument(format!(
                "{} 输出达到模型当前 max_tokens 上限，未形成完整 JSON；请减少本次输入规模或提高模型配置的最大输出后重试。",
                call.prompt_name,
            )));
        }
        let (response, parsed_output) = self
            .service
            .validate_llm_response_using(
                &request,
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
        self.service
            .save_completed_llm_call_checkpoint(CompletedLlmCallCheckpointInput {
                workflow_run_id: scope.workflow_run_id,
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
                    finish_reason: response.finish_reason.clone(),
                    artifacts_json: None,
                },
            })
            .await?;
        Ok(MangaModelOutput {
            response_text,
            usage: response.usage,
        })
    }

    fn image_generator(&self) -> &dyn MangaPipelinePageImageGenerator {
        self.page_image_generator
    }
}
