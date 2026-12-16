pub(super) async fn claim_worker(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(input): Json<AgentWorkerClaimRequest>,
) -> Result<Response, ApiError> {
    authorize_worker_request(&state, &headers)?;
    input
        .validate()
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    match agent_actions::claim_agent_worker_request(state.runtime(), &input.worker_id).await? {
        Some(request) => Ok(Json(request).into_response()),
        None => Ok(StatusCode::NO_CONTENT.into_response()),
    }
}

pub(super) async fn load_agent_context(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<AgentRunPayload>>,
) -> Result<Json<AgentWorkerRunContextWire>, ApiError> {
    authorize_worker_request(&state, &headers)?;
    a4n_agent_runtime_contract::validate_agent_run(&request)
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    agent_actions::load_agent_run_context(state.runtime(), &request)
        .await
        .map(Json)
        .map_err(Into::into)
}

















pub(super) async fn mark_agent_worker_recovery_required(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(input): Json<AgentWorkerRecoveryRequest>,
) -> Result<Json<Value>, ApiError> {
    authorize_worker_request(&state, &headers)?;
    input
        .validate()
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    agent_actions::mark_agent_worker_recovery_required(state.runtime(), &input).await?;
    Ok(Json(Value::Null))
}













pub(super) async fn fail_agent_worker_run(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(input): Json<AgentWorkerFailureRequest>,
) -> Result<Json<Value>, ApiError> {
    authorize_worker_request(&state, &headers)?;
    input
        .validate()
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    agent_actions::fail_agent_worker_run(state.runtime(), &input).await?;
    Ok(Json(Value::Null))
}


pub(super) async fn complete_agent_worker_run(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(input): Json<AgentWorkerCompletionRequest>,
) -> Result<Json<AgentWorkerCompletionSnapshotWire>, ApiError> {
    authorize_worker_request(&state, &headers)?;
    input
        .validate()
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    agent_actions::complete_agent_worker_run(state.runtime(), &input)
        .await
        .map(Json)
        .map_err(Into::into)
}








pub(super) async fn command(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<AgentHostCommandPayload>>,
) -> Result<Json<Value>, ApiError> {
    authorize_worker_request(&state, &headers)?;
    request
        .validate()
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    request
        .payload
        .validate()
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    let user_id = agent_actions::authorize_agent_host_command(state.runtime(), &request).await?;
    let value =
        super::commands::dispatch_agent_host_command_value(state.runtime(), user_id, request)
            .await?;
    Ok(Json(value))
}

pub(super) async fn agent_package_execution_enabled(
    State(state): State<ServerState>,
    headers: HeaderMap,
) -> Result<Json<AgentWorkerPackageExecutionResponse>, ApiError> {
    authorize_worker_request(&state, &headers)?;
    let enabled = agent_actions::agent_package_execution_enabled(state.runtime()).await?;
    Ok(Json(AgentWorkerPackageExecutionResponse { enabled }))
}

pub(super) async fn cancel_agent_generation(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(input): Json<AgentWorkerCancelGenerationRequest>,
) -> Result<Json<Value>, ApiError> {
    authorize_worker_request(&state, &headers)?;
    agent_actions::cancel_agent_owned_generation_task(
        state.runtime(),
        input.user_id,
        &input.task_id,
        input.attempt,
    )
    .await?;
    Ok(Json(Value::Null))
}


pub(super) async fn cancel_agent_workflow(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(input): Json<AgentWorkerCancelWorkflowRequest>,
) -> Result<Json<Value>, ApiError> {
    authorize_worker_request(&state, &headers)?;
    agent_actions::cancel_agent_owned_workflow(
        state.runtime(),
        input.workflow_run_id,
        &input.reason,
    )
    .await?;
    Ok(Json(Value::Null))
}


pub(super) async fn read_agent_wait(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(input): Json<AgentWorkerWaitRequest>,
) -> Result<Json<Value>, ApiError> {
    authorize_worker_request(&state, &headers)?;
    let value = agent_actions::read_external_task_wait(
        state.runtime(),
        AgentExternalTaskWaitSnapshot {
            run_id: input.run_id,
            owner_user_id: input.owner_user_id,
            scope: input.scope,
            execution_id: input.execution_id,
            tool_name: input.tool_name,
            arguments_json: input.arguments_json,
            duration_exhausted: input.duration_exhausted,
        },
        input.runtime_config_snapshot,
    )
    .await?;
    Ok(Json(value))
}

pub(super) async fn agent_llm_capabilities(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(input): Json<AgentWorkerLlmCapabilitiesRequest>,
) -> Result<Json<a4n_agent_runtime_contract::AgentLlmCapabilities>, ApiError> {
    authorize_worker_request(&state, &headers)?;
    input
        .validate()
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    agent_actions::agent_llm_capabilities(
        state.runtime(),
        input.user_id,
        input.snapshot,
        input.config_id,
    )
    .await
    .map(Json)
    .map_err(Into::into)
}

pub(super) async fn agent_chat(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(input): Json<AgentWorkerChatRequest>,
) -> Result<Response, ApiError> {
    authorize_worker_request(&state, &headers)?;
    input
        .validate()
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    let request = restore_model_request_wire(input.request)
        .map_err(|error| ApiError::bad_request(format!("Agent LLM request 无效: {error}")))?;
    let chunks = agent_actions::agent_chat_stream(
        state.runtime(),
        input.user_id,
        input.snapshot,
        input.config_id,
        request,
    )
    .await?;
    let mut response_headers = HeaderMap::new();
    response_headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-transform"),
    );
    response_headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
    Ok((
        response_headers,
        Sse::new(agent_chat_sse_stream(chunks)).keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(5))
                .text("keep-alive"),
        ),
    )
        .into_response())
}

pub(super) async fn prepare_agent_chat(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(input): Json<AgentWorkerChatRequest>,
) -> Result<Json<Value>, ApiError> {
    authorize_worker_request(&state, &headers)?;
    input
        .validate()
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    let request = restore_model_request_wire(input.request)
        .map_err(|error| ApiError::bad_request(format!("Agent LLM request 无效: {error}")))?;
    let request = agent_actions::prepare_agent_chat_request(
        state.runtime(),
        input.user_id,
        input.snapshot,
        input.config_id,
        request,
    )
    .await?;
    Ok(Json(model_request_wire_value(&request)?))
}

pub(super) async fn project_agent_editor(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(input): Json<AgentWorkerEditorProjectionRequest>,
) -> Result<Json<VisualPlanProjection>, ApiError> {
    authorize_worker_request(&state, &headers)?;
    agent_actions::project_agent_editor_draft(state.runtime(), &input.plan, &input.view)
        .map(Json)
        .map_err(Into::into)
}

fn agent_chat_sse_stream<S>(
    chunks: S,
) -> impl Stream<Item = Result<Event, Infallible>> + Send + 'static
where
    S: Stream<Item = Result<ChatChunk, AppError>> + Send + 'static,
{
    stream::unfold(
        (Box::pin(chunks), false),
        |(mut chunks, finished)| async move {
            if finished {
                return None;
            }
            match chunks.as_mut().next().await {
                Some(Ok(chunk)) => Some((Ok(chat_chunk_event(chunk)), (chunks, false))),
                Some(Err(error)) => Some((Ok(chat_error_event(error)), (chunks, true))),
                None => None,
            }
        },
    )
}

fn chat_chunk_event(chunk: ChatChunk) -> Event {
    Event::default()
        .event("chunk")
        .data(serde_json::to_string(&chunk).expect("ChatChunk must remain serializable"))
}

fn chat_error_event(error: AppError) -> Event {
    Event::default()
        .event("error")
        .data(serde_json::json!({ "message": error.to_string() }).to_string())
}

fn authorize_worker_request(state: &ServerState, headers: &HeaderMap) -> Result<(), ApiError> {
    let provided = headers
        .get(AGENT_WORKER_AUTH_HEADER)
        .and_then(|value| value.to_str().ok());
    if state.agent_worker_token_matches(provided) {
        Ok(())
    } else {
        Err(ApiError::unauthorized("Agent worker 身份验证失败"))
    }
}
