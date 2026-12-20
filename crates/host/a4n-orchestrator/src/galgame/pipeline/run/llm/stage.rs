use a4n_api_contract::galgame::GalgameProgressReporter;
use a4n_db::workflow::{self, load_completed_llm_call_checkpoint};
use a4n_domain::{galgame::GalgamePipelineStartStage as Stage, media_authoring::AdaptationTarget};
use a4n_error::AppError;
use a4n_galgame_host_contract::pipeline::should_restore_galgame_stage_checkpoint;
use a4n_galgame_host_contract::pipeline::{
    GALGAME_PIPELINE_WORKFLOW_KIND, GalgameModelOutputValidator, GalgameModelStageRequest,
    GalgamePipelineHostPort, GalgamePipelineRunRequest,
};
use a4n_llm_provider_contract::provider::{LlmTraceContext, is_truncated_finish_reason};
use a4n_prompt::rendering::PromptRenderer;
use serde_json::{Value, json};

use crate::{
    OrchestratorContext,
    structured_llm::{
        ensure_checkpoint_parsed_output_matches, is_output_error, parse_strict_json_response,
    },
    workflow::{
        CompletedLlmCallCheckpoint, CompletedLlmCallCheckpointInput,
        workflow_checkpoint_contract_app_error,
    },
};

use super::super::progress::ensure_galgame_pipeline_not_cancelled;

pub(in crate::galgame) struct GalgamePipelineHost<'a> {
    pub(in crate::galgame) service: &'a OrchestratorContext,
    pub(in crate::galgame) request: &'a GalgamePipelineRunRequest,
    pub(in crate::galgame) prompt_renderer: &'a dyn PromptRenderer,
    pub(in crate::galgame) progress_reporter: Option<&'a GalgameProgressReporter>,
}

#[async_trait::async_trait]
impl GalgamePipelineHostPort for GalgamePipelineHost<'_> {
    async fn ensure_adaptation(&self, chapter_id: i64) -> Result<(), AppError> {
        let request = self.request;
        ensure_galgame_pipeline_not_cancelled(self.service, request.workflow_run_id).await?;
        let mut sources = a4n_db::project::resolve_snapshot_sources(
            self.service.database.executor(),
            request.input.project_id,
            request.root_project_id,
            request.source_snapshot_id,
            &[chapter_id],
        )
        .await?;
        let source = sources.pop().ok_or_else(|| {
            AppError::NotFound(format!("Galgame 改编来源章节不存在: {chapter_id}"))
        })?;
        self.service
            .ensure_adaptation_plan(
                &source,
                AdaptationTarget::Galgame,
                request.workflow_run_id,
                GALGAME_PIPELINE_WORKFLOW_KIND,
                self.prompt_renderer,
                None,
                None,
            )
            .await?;
        Ok(())
    }

    async fn report_progress(&self, stage: Stage, message: &str) -> Result<(), AppError> {
        self.service
            .report_pipeline_progress(
                self.request.workflow_run_id,
                Some(&self.request.input.task_id),
                self.progress_reporter,
                stage,
                stage.order() as u32,
                message,
            )
            .await
    }

    async fn run_model_stage(
        &self,
        input: GalgameModelStageRequest,
        marked_projection: &Value,
        validator: &dyn GalgameModelOutputValidator,
    ) -> Result<(), AppError> {
        let service = self.service;
        let scope = self.request;
        let info = input.stage.info();
        let stage = info.stage;
        let run_id = scope.workflow_run_id;
        let project_id = scope.input.project_id;
        let prompt_name = info.prompt_name;
        let key = info.checkpoint_key;
        ensure_galgame_pipeline_not_cancelled(service, run_id).await?;
        service
            .mark_workflow_current_step(run_id, stage.key())
            .await?;
        let fingerprint_user = input
            .fingerprint_user_prompt
            .unwrap_or_else(|| input.user_prompt.clone());
        let request = crate::galgame::prompt_request::build_stage_request(
            self.prompt_renderer,
            project_id,
            prompt_name,
            marked_projection,
            input.user_prompt,
        )
        .await?;
        let mut fingerprint = json!({
            "request": request.snapshot_value()?,
            "workflow": GALGAME_PIPELINE_WORKFLOW_KIND,
            "stage": stage.key(),
            "checkpoint_key": key,
            "prompt_name": prompt_name,
            "user_prompt": fingerprint_user,
            "temperature": 0.25,
        });
        if stage == Stage::CharacterStaging {
            fingerprint["shared_adaptation_projection"] = marked_projection.clone();
        }
        let validate = |raw: &str| {
            let parsed = parse_strict_json_response::<Value>(raw, prompt_name);
            async move { validator.validate(parsed?).await }
        };

        if should_restore_galgame_stage_checkpoint(
            scope.input.resume_from_checkpoint,
            scope.input.start_from_stage,
            stage.order(),
        ) {
            if let Some(checkpoint) =
                load_completed_llm_call_checkpoint(&service.database, run_id, key, &fingerprint)
                    .await?
            {
                let validation = match validate(&checkpoint.response_content).await {
                    Ok(canonical) => ensure_checkpoint_parsed_output_matches(
                        &checkpoint.parsed_output,
                        &canonical,
                        key,
                    ),
                    Err(error) if is_output_error(&error) => Err(error),
                    Err(error) => return Err(error),
                };
                return service
                    .validate_llm_call_output(run_id, key, &fingerprint, validation)
                    .await;
            }
            if scope
                .input
                .start_from_stage
                .is_some_and(|start| stage.order() < start.order())
            {
                return Err(AppError::InvalidState {
                    current: format!("{key}_checkpoint_missing"),
                    operation: format!("从 {} 阶段重启 Galgame 管线", stage.key()),
                });
            }
        }

        let sha = workflow::llm_call_checkpoint_fingerprint_sha256(&fingerprint)
            .map_err(workflow_checkpoint_contract_app_error)?;
        let request = request.with_trace_context(LlmTraceContext {
            project_id: Some(project_id),
            root_project_id: Some(scope.root_project_id),
            workflow: GALGAME_PIPELINE_WORKFLOW_KIND.into(),
            step_key: stage.key().into(),
            generation_run_id: None,
            workflow_run_id: Some(run_id),
            call_key: Some(key.into()),
            input_fingerprint_sha256: Some(sha),
            context_plan_json: None,
            context_pack_refs_json: None,
        });
        let response = service.stream_complete_llm(request.clone()).await?;
        ensure_galgame_pipeline_not_cancelled(service, run_id).await?;
        if is_truncated_finish_reason(response.finish_reason.as_deref()) {
            return Err(AppError::InvalidState {
                current: format!("{prompt_name}_response_truncated"),
                operation: "执行 Galgame 管线 LLM 阶段".into(),
            });
        }
        let (response, parsed_output) = service
            .validate_llm_response_using(&request, response, prompt_name, None, validate)
            .await?;
        ensure_galgame_pipeline_not_cancelled(service, run_id).await?;
        service
            .save_completed_llm_call_checkpoint(CompletedLlmCallCheckpointInput {
                workflow_run_id: run_id,
                call_key: key.into(),
                call_order: stage.order(),
                input_fingerprint_json: fingerprint,
                checkpoint: CompletedLlmCallCheckpoint {
                    parsed_output,
                    response_content: response.message.content,
                    usage: response
                        .usage
                        .as_ref()
                        .map(serde_json::to_value)
                        .transpose()?,
                    finish_reason: response.finish_reason,
                    artifacts_json: Some(json!({"stage": stage.key(), "prompt_name": prompt_name})),
                },
            })
            .await
    }
}
