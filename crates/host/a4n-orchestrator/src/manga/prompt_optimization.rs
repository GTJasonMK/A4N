mod request;

use a4n_api_contract::manga::{
    MANGA_PROMPT_OPTIMIZATION_PROMPT_NAME, MangaModelCall, MangaModelOutput,
    MangaModelOutputValidator, MangaPagePromptSummary, MangaPromptOptimizationDraft,
    MangaPromptOptimizationHost, MangaRecordApplicationPort, OptimizeMangaPromptInput,
    manga_prompt_optimization_call_key,
};
use a4n_domain::collaboration::ProjectAccessRole;
use a4n_error::AppError;
use a4n_llm_provider_contract::provider::is_truncated_finish_reason;
use a4n_prompt::rendering::PromptRenderer;
use std::sync::OnceLock;

use crate::{
    OrchestratorContext,
    workflow::{UpsertWorkflowRunInput, WORKFLOW_STATUS_RUNNING, attach_llm_call_checkpoint_trace},
};

impl OrchestratorContext {
    pub(super) async fn optimize_manga_record_prompt(
        &self,
        user_id: i64,
        input: OptimizeMangaPromptInput,
        renderer: &dyn PromptRenderer,
        records: &dyn MangaRecordApplicationPort,
    ) -> Result<MangaPagePromptSummary, AppError> {
        let host = MangaOptimizationHost {
            service: self,
            renderer,
            user_id,
            prompt_id: input.prompt_id,
            workflow_run_id: OnceLock::new(),
        };
        let result = records.optimize_prompt(user_id, input, &host).await;
        let Some(workflow_run_id) = host.workflow_run_id.get().copied() else {
            result?;
            return Err(AppError::ConfigError("漫画提示词优化缺少工作流".into()));
        };
        self.finalize_workflow_result(workflow_run_id, result, "漫画提示词优化")
            .await
    }
}

struct MangaOptimizationHost<'a> {
    service: &'a OrchestratorContext,
    renderer: &'a dyn PromptRenderer,
    user_id: i64,
    prompt_id: i64,
    workflow_run_id: OnceLock<i64>,
}

#[async_trait::async_trait]
impl MangaPromptOptimizationHost for MangaOptimizationHost<'_> {
    async fn prepare(
        &self,
        draft: &MangaPromptOptimizationDraft,
    ) -> Result<(i64, MangaModelCall), AppError> {
        if draft.prompt_id != self.prompt_id {
            return Err(AppError::Forbidden(
                "漫画提示词优化回调超出当前提示词范围".into(),
            ));
        }
        if self.workflow_run_id.get().is_some() {
            return Err(AppError::ConfigError("漫画提示词优化重复登记工作流".into()));
        }
        self.service
            .verify_project_or_derived_family_access_for_role_validated(
                self.user_id,
                draft.project_id,
                ProjectAccessRole::Editor,
            )
            .await?;
        let mut request =
            request::build_manga_prompt_optimization_request(self.renderer, draft).await?;
        let input_fingerprint = a4n_llm_trace::context_aware_chat_request_trace_json(&request)?;
        let call_key = manga_prompt_optimization_call_key(draft.prompt_id);
        let run = self
            .service
            .begin_or_resume_workflow_run_validated(UpsertWorkflowRunInput {
                business_key: format!("manga_prompt_optimization:{}", draft.prompt_id),
                workflow_kind: MANGA_PROMPT_OPTIMIZATION_PROMPT_NAME.into(),
                project_id: Some(draft.project_id),
                root_project_id: None,
                source_snapshot_id: None,
                scope_table: Some("chapter_manga_prompt".into()),
                scope_id: Some(draft.prompt_id),
                chapter_id: Some(draft.chapter_id),
                mode: None,
                input_fingerprint_json: Some(input_fingerprint.clone()),
                status: WORKFLOW_STATUS_RUNNING.into(),
                current_step_key: Some(call_key.clone()),
                active_task_id: None,
                can_resume: true,
                resume_block_reason: None,
                error_message: None,
            })
            .await?;
        self.workflow_run_id
            .set(run.id)
            .map_err(|_| AppError::ConfigError("漫画提示词优化重复登记工作流".into()))?;
        attach_llm_call_checkpoint_trace(&mut request, run.id, &call_key, &input_fingerprint)?;
        Ok((
            run.id,
            MangaModelCall {
                request,
                prompt_name: call_key.clone(),
                input_fingerprint,
                call_key,
                call_order: 1,
            },
        ))
    }

    async fn run_model(
        &self,
        workflow_run_id: i64,
        call: MangaModelCall,
        validator: &dyn MangaModelOutputValidator,
    ) -> Result<MangaModelOutput, AppError> {
        let response = self
            .service
            .stream_complete_llm(call.request.clone())
            .await
            .map_err(manga_prompt_optimization_llm_error)?;
        if is_truncated_finish_reason(response.finish_reason.as_deref()) {
            return Err(AppError::InvalidArgument(
                "优化漫画提示词输出达到当前 max_tokens 上限，返回 JSON 被截断；请在模型配置中提高 max_output_tokens，或缩短本次提示词后重试".into(),
            ));
        }
        self.service
            .validate_and_checkpoint_manga_model(workflow_run_id, call, response, validator, None)
            .await
    }
}

fn manga_prompt_optimization_llm_error(error: AppError) -> AppError {
    match error {
        AppError::Cancelled => AppError::Cancelled,
        other => AppError::LlmError(format!("优化漫画提示词失败: {other}")),
    }
}

#[cfg(test)]
mod tests;
