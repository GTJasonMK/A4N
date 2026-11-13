use a4n_config_read_worker_contract::{
    BootstrapLlmCommand, CONFIG_MUTATION_BASELINE_LLM_OPERATION,
    CONFIG_MUTATION_CREATE_LLM_OPERATION, CONFIG_MUTATION_DELETE_LLM_OPERATION,
    CONFIG_MUTATION_SET_DEFAULT_LLM_OPERATION, CONFIG_MUTATION_UPDATE_LLM_OPERATION,
};
use a4n_db::config::LlmConfigRecordInput;
use a4n_llm_config::{CreateLlmConfigInput, normalize_create_llm_config_input};

impl WorkerState {
    async fn baseline_llm(
        &self,
        request: WorkerEnvelope<BootstrapLlmCommand>,
    ) -> Result<bool, WorkerFailure> {
        let input = request.payload.0.clone();
        self.bootstrap_model(
            &request,
            CONFIG_MUTATION_BASELINE_LLM_OPERATION,
            ModelDraft::Llm(input.config),
            input.base_url,
            input.api_key,
        )
        .await
    }
    async fn create_llm(
        &self,
        request: WorkerEnvelope<CreateLlmCommand>,
    ) -> Result<LlmConfigSummary, WorkerFailure> {
        let draft = ModelDraft::Llm(request.payload.0.clone());
        summarize_llm(
            self.write_model(&request, CONFIG_MUTATION_CREATE_LLM_OPERATION, draft, None)
                .await?,
        )
    }
    async fn update_llm(
        &self,
        request: WorkerEnvelope<UpdateLlmCommand>,
    ) -> Result<LlmConfigSummary, WorkerFailure> {
        let draft = ModelDraft::Llm(request.payload.input.config.clone());
        summarize_llm(
            self.write_model(
                &request,
                CONFIG_MUTATION_UPDATE_LLM_OPERATION,
                draft,
                Some((
                    request.payload.config_id,
                    request.payload.input.expected_revision,
                )),
            )
            .await?,
        )
    }
    async fn set_default_llm(
        &self,
        request: WorkerEnvelope<ConfigIdInput>,
    ) -> Result<(), WorkerFailure> {
        self.select_default_model(
            request,
            CONFIG_MUTATION_SET_DEFAULT_LLM_OPERATION,
            ModelModality::Llm,
        )
        .await
    }
    async fn delete_llm(
        &self,
        request: WorkerEnvelope<ConfigIdInput>,
    ) -> Result<(), WorkerFailure> {
        self.delete_owned_model(
            request,
            CONFIG_MUTATION_DELETE_LLM_OPERATION,
            ModelModality::Llm,
        )
        .await
    }
}

fn llm_record_input(
    input: CreateLlmInput,
    bound: ResolvedModelBinding,
) -> Result<LlmConfigRecordInput, WorkerFailure> {
    bound
        .identity
        .validate_cache_options(
            input
                .extra_body_json
                .as_ref()
                .is_some_and(|value| value.get("prompt_cache_options").is_some()),
        )
        .map_err(WorkerFailure::invalid_request)?;
    let normalized = normalize_create_llm_config_input(CreateLlmConfigInput {
        name: &input.name,
        provider: bound.service.adapter.backend_id(),
        base_url: bound.required_base_url().map_err(app_error)?,
        api_key_encrypted: bound.api_key.as_deref(),
        model: &input.model,
        max_concurrent: input.max_concurrent,
        timeout_secs: input.timeout_secs,
        max_context_tokens: input.max_context_tokens,
        max_output_tokens: input.max_output_tokens,
        agent_protocol: input.agent_protocol,
        extra_body_json: input.extra_body_json,
    })
    .map_err(app_error)?;
    Ok(LlmConfigRecordInput {
        access: bound.access,
        name: normalized.name,
        provider: normalized.provider,
        base_url: normalized.base_url,
        api_key_encrypted: None,
        model: normalized.model,
        max_concurrent: normalized.max_concurrent,
        timeout_secs: normalized.timeout_secs,
        max_context_tokens: normalized.max_context_tokens,
        max_output_tokens: normalized.max_output_tokens,
        extra_body_json: normalized.extra_body_json,
        agent_protocol: normalized.agent_protocol,
        pricing_json: pricing_json(input.pricing).map_err(app_error)?,
    })
}
