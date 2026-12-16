use a4n_api_contract::video::{
    DownstreamConflictStrategy, OptimizeChapterVideoPromptInput, UpdateChapterVideoPromptInput,
    VIDEO_PROMPT_DEPENDENCY_VIDEO_DELETION_REASON, VideoPromptDeleteResult, VideoPromptMutation,
    VideoPromptMutationApplicationPort, VideoPromptMutationOutcome, VideoPromptUpdateResult,
};
use a4n_domain::collaboration::ProjectAccessRole;
use a4n_error::AppError;
use a4n_llm_context::context_aware_prompt_request;
use a4n_llm_provider_contract::provider::{
    ChatRequest, LlmTraceContext, is_truncated_finish_reason,
};
use a4n_llm_trace::context_aware_chat_request_trace_json;
use a4n_video_host_contract::prompt_optimization::{
    BeginVideoPromptOptimization, OPTIMIZATION_PROMPT_NAME,
    VIDEO_PROMPT_OPTIMIZATION_ASSEMBLY_CALL_KEY, VideoPromptOptimizationHost,
    VideoPromptOptimizationModelOutput, VideoPromptOptimizationRequest, VideoPromptOptimizationRun,
    VideoPromptOptimizationValidator, video_prompt_optimization_call_key,
    video_prompt_optimization_output_schema,
};
use async_trait::async_trait;
use serde_json::{Value, json};

use crate::{
    OrchestratorContext,
    workflow::{UpsertWorkflowRunInput, WORKFLOW_STATUS_RUNNING},
};

#[async_trait]
impl VideoPromptMutationApplicationPort for OrchestratorContext {
    async fn update_chapter_video_prompt(
        &self,
        user_id: i64,
        prompt_id: i64,
        input: UpdateChapterVideoPromptInput,
    ) -> Result<VideoPromptUpdateResult, AppError> {
        let outcome = self
            .apply_video_prompt_mutation(user_id, prompt_id, VideoPromptMutation::Update { input })
            .await?;
        updated_prompt_result(outcome)
    }

    async fn delete_chapter_video_prompt(
        &self,
        user_id: i64,
        prompt_id: i64,
        downstream_strategy: DownstreamConflictStrategy,
    ) -> Result<VideoPromptDeleteResult, AppError> {
        let outcome = self
            .apply_video_prompt_mutation(
                user_id,
                prompt_id,
                VideoPromptMutation::Delete {
                    downstream_strategy,
                },
            )
            .await?;
        Ok(VideoPromptDeleteResult {
            deletion: outcome.deletion,
        })
    }

    async fn optimize_chapter_video_prompt(
        &self,
        user_id: i64,
        prompt_id: i64,
        input: OptimizeChapterVideoPromptInput,
        prompt_renderer: &dyn a4n_api_contract::prompt::PromptRenderPort,
    ) -> Result<VideoPromptUpdateResult, AppError> {
        let mut host = OptimizationHost {
            service: self,
            prompt_renderer,
            user_id,
            prompt_id,
            request: None,
        };
        let outcome = self
            .video_prompt_write
            .optimize_video_prompt(user_id, prompt_id, input, &mut host)
            .await;
        let Some(workflow_run_id) = host.workflow_run_id() else {
            outcome?;
            return Err(AppError::ConfigError("视频提示词优化缺少工作流".into()));
        };
        let result = match outcome {
            Ok(outcome) => self
                .synchronize_prompt_cancellations(outcome)
                .await
                .and_then(updated_prompt_result),
            Err(error) => Err(error),
        };
        self.finalize_workflow_result(workflow_run_id, result, "视频提示词优化")
            .await
    }
}

impl OrchestratorContext {
    async fn apply_video_prompt_mutation(
        &self,
        user_id: i64,
        prompt_id: i64,
        mutation: VideoPromptMutation,
    ) -> Result<VideoPromptMutationOutcome, AppError> {
        let outcome = self
            .video_prompt_write
            .mutate_video_prompt(user_id, prompt_id, mutation)
            .await?;
        self.synchronize_prompt_cancellations(outcome).await
    }

    async fn synchronize_prompt_cancellations(
        &self,
        mut outcome: VideoPromptMutationOutcome,
    ) -> Result<VideoPromptMutationOutcome, AppError> {
        for cancellation in std::mem::take(&mut outcome.cancelled_workflows) {
            self.apply_workflow_cancellation_side_effects(
                cancellation,
                VIDEO_PROMPT_DEPENDENCY_VIDEO_DELETION_REASON,
            )
            .await
            .map_err(|error| AppError::InvalidState {
                current: "video_prompt_mutation_committed".into(),
                operation: format!("视频提示词变更已提交，队列取消同步失败：{error}"),
            })?;
        }
        Ok(outcome)
    }
}

fn updated_prompt_result(
    outcome: VideoPromptMutationOutcome,
) -> Result<VideoPromptUpdateResult, AppError> {
    let prompt = outcome.prompt.ok_or_else(|| {
        AppError::Internal(anyhow::anyhow!(
            "Video Worker did not return the updated prompt"
        ))
    })?;
    Ok(VideoPromptUpdateResult {
        prompt,
        deletion: outcome.deletion,
    })
}

struct OptimizationHost<'a> {
    service: &'a OrchestratorContext,
    prompt_renderer: &'a dyn a4n_api_contract::prompt::PromptRenderPort,
    user_id: i64,
    prompt_id: i64,
    request: Option<ChatRequest>,
}

impl OptimizationHost<'_> {
    fn workflow_run_id(&self) -> Option<i64> {
        self.request
            .as_ref()
            .and_then(|request| request.trace_context.as_ref())
            .and_then(|trace| trace.workflow_run_id)
    }
}

#[async_trait]
impl VideoPromptOptimizationHost for OptimizationHost<'_> {
    async fn prepare(&mut self, input: VideoPromptOptimizationRequest) -> Result<Value, AppError> {
        let VideoPromptOptimizationRequest {
            project_id,
            payload,
            context_manifest,
            source_fingerprint_sha256,
        } = input;
        self.service
            .verify_project_permission(project_id, self.user_id, ProjectAccessRole::Editor)
            .await?;
        let variables = std::collections::HashMap::from([("payload".to_string(), json!(payload))]);
        let definition = self
            .prompt_renderer
            .render_request_definition(
                VIDEO_PROMPT_OPTIMIZATION_ASSEMBLY_CALL_KEY,
                OPTIMIZATION_PROMPT_NAME,
                &variables,
                Some(project_id),
            )
            .await?;
        let request = context_aware_prompt_request(definition, context_manifest, Some(0.25), None)?
            .with_prompt_assembly_key(VIDEO_PROMPT_OPTIMIZATION_ASSEMBLY_CALL_KEY)
            .with_json_schema_response_format(
                OPTIMIZATION_PROMPT_NAME,
                video_prompt_optimization_output_schema(),
                false,
            )?
            .with_trace_context(LlmTraceContext {
                project_id: Some(project_id),
                root_project_id: None,
                workflow: a4n_video::VIDEO_PROMPT_OPTIMIZATION_WORKFLOW_KIND.into(),
                step_key: "optimize_chapter_video_prompt".into(),
                generation_run_id: None,
                workflow_run_id: None,
                call_key: Some(video_prompt_optimization_call_key(self.prompt_id)),
                input_fingerprint_sha256: Some(source_fingerprint_sha256),
                context_plan_json: None,
                context_pack_refs_json: None,
            });
        let audit = context_aware_chat_request_trace_json(&request)?;
        self.request = Some(request);
        Ok(audit)
    }

    async fn begin(
        &mut self,
        input: BeginVideoPromptOptimization,
    ) -> Result<VideoPromptOptimizationRun, AppError> {
        let trace = self
            .request
            .as_mut()
            .and_then(|request| request.trace_context.as_mut())
            .ok_or_else(|| AppError::ConfigError("缺少视频提示词优化模型请求的追踪信息".into()))?;
        let project_id = trace
            .project_id
            .ok_or_else(|| AppError::ConfigError("视频提示词优化工作流缺少项目".into()))?;
        let input_fingerprint_sha256 =
            a4n_db::workflow::llm_call_checkpoint_fingerprint_sha256(&input.input_fingerprint_json)
                .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
        let run = self
            .service
            .begin_or_resume_workflow_run_validated(UpsertWorkflowRunInput {
                business_key: format!("video_prompt_optimization:{project_id}:{}", self.prompt_id),
                workflow_kind: trace.workflow.clone(),
                project_id: Some(project_id),
                root_project_id: None,
                source_snapshot_id: None,
                scope_table: Some("chapter_video_prompt".into()),
                scope_id: Some(self.prompt_id),
                chapter_id: Some(input.chapter_id),
                mode: Some(input.mode),
                input_fingerprint_json: Some(input.input_fingerprint_json),
                status: WORKFLOW_STATUS_RUNNING.into(),
                current_step_key: trace.call_key.clone(),
                active_task_id: None,
                can_resume: true,
                resume_block_reason: None,
                error_message: None,
            })
            .await?;
        trace.workflow_run_id = Some(run.id);
        trace.input_fingerprint_sha256 = Some(input_fingerprint_sha256.clone());
        Ok(VideoPromptOptimizationRun {
            workflow_run_id: run.id,
            input_fingerprint_sha256,
        })
    }

    async fn model(
        &mut self,
        validator: &mut dyn VideoPromptOptimizationValidator,
    ) -> Result<VideoPromptOptimizationModelOutput, AppError> {
        let request = self
            .request
            .as_ref()
            .ok_or_else(|| AppError::ConfigError("缺少视频提示词优化模型请求".into()))?;
        let response = self
            .service
            .stream_complete_llm(request.clone())
            .await
            .map_err(|error| crate::video::video_llm_step_error(OPTIMIZATION_PROMPT_NAME, error))?;
        if is_truncated_finish_reason(response.finish_reason.as_deref()) {
            return Err(AppError::InvalidArgument(
                "优化视频提示词输出达到模型 max_output_tokens 上限，返回 JSON 被截断；请提高模型输出上限，或缩短本次提示词后重试".into(),
            ));
        }
        let validator = tokio::sync::Mutex::new(validator);
        self.service
            .validate_llm_response_using(request, response, OPTIMIZATION_PROMPT_NAME, None, |raw| {
                let raw = raw.to_owned();
                let validator = &validator;
                async move { validator.lock().await.validate(&raw).await }
            })
            .await
            .map(|(response, ())| VideoPromptOptimizationModelOutput {
                response_text: response.message.content,
                usage: response.usage,
                finish_reason: response.finish_reason,
            })
    }
}
