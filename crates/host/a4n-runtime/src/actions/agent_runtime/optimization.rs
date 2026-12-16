use super::*;

/// Execute Agent-native domain commands on the Control-owned Runtime.
///
/// External workers use this boundary for commands that are intentionally not
/// ordinary Web manifest routes. The domain adapters below remain the single
/// owner of resource checks and business behavior.
pub async fn dispatch_agent_host_command(
    state: &AppState,
    user_id: i64,
    scope: AgentScope,
    run_id: i64,
    turn_id: i64,
    execution_id: Option<i64>,
    lease_token: String,
    command: String,
    arguments: Value,
) -> Result<Value, AppError> {
    if !scope.allowed_tools.is_empty()
        && !scope
            .allowed_tools
            .iter()
            .any(|allowed| allowed == &command)
    {
        return Err(AppError::Forbidden(format!(
            "Agent scope 不允许使用工具: {command}"
        )));
    }
    match command.as_str() {
        "locate_writing_target" => {
            let input = parse_arguments::<LocateWritingTargetInput>(arguments, &command)?;
            serde_json::to_value(locate_writing_target(state, user_id, &scope, input).await?)
                .map_err(AppError::from)
        }
        "inspect_project_context" => {
            let project_id = scope
                .project_id
                .ok_or_else(|| AppError::InvalidArgument("内容优化需要绑定项目".into()))?;
            let chapter_id = scope
                .chapter_id
                .ok_or_else(|| AppError::InvalidArgument("内容优化需要绑定章节".into()))?;
            let input = parse_arguments::<
                a4n_api_contract::optimize::InspectOptimizationContextInput,
            >(arguments, &command)?;
            serde_json::to_value(
                state
                    .optimize_agent_tool_application()
                    .inspect_context(user_id, project_id, chapter_id, input)
                    .await?,
            )
            .map_err(AppError::from)
        }
        "read_project_context" => {
            let project_id = scope
                .project_id
                .ok_or_else(|| AppError::InvalidArgument("内容优化需要绑定项目".into()))?;
            let chapter_id = scope
                .chapter_id
                .ok_or_else(|| AppError::InvalidArgument("内容优化需要绑定章节".into()))?;
            let input = parse_arguments::<a4n_api_contract::optimize::ReadOptimizationContextInput>(
                arguments, &command,
            )?;
            serde_json::to_value(
                state
                    .optimize_agent_tool_application()
                    .read_context(user_id, project_id, chapter_id, input)
                    .await?,
            )
            .map_err(AppError::from)
        }
        "search_project_context" => {
            let project_id = scope
                .project_id
                .ok_or_else(|| AppError::InvalidArgument("内容优化需要绑定项目".into()))?;
            let chapter_id = scope
                .chapter_id
                .ok_or_else(|| AppError::InvalidArgument("内容优化需要绑定章节".into()))?;
            let input = parse_arguments::<
                a4n_api_contract::optimize::SearchOptimizationContextInput,
            >(arguments, &command)?;
            serde_json::to_value(
                state
                    .optimize_agent_tool_application()
                    .search_context(user_id, project_id, chapter_id, input)
                    .await?,
            )
            .map_err(AppError::from)
        }
        "edit_article" => {
            let project_id = scope
                .project_id
                .ok_or_else(|| AppError::InvalidArgument("内容优化需要绑定项目".into()))?;
            let chapter_id = scope
                .chapter_id
                .ok_or_else(|| AppError::InvalidArgument("内容优化需要绑定章节".into()))?;
            let input = parse_arguments::<
                a4n_api_contract::optimize::OptimizationArticlePatchToolInput,
            >(arguments, &command)?;
            serde_json::to_value(
                state
                    .optimize_agent_tool_application()
                    .propose_article_patch(user_id, project_id, chapter_id, turn_id, input)
                    .await?,
            )
            .map_err(AppError::from)
        }
        "apply_optimization_patches" => {
            let input = parse_arguments::<
                HostInput<a4n_api_contract::optimize::ApplyOptimizationPatchesInput>,
            >(arguments, &command)?
            .input;
            serde_json::to_value(
                crate::actions::agent_domains::content_optimization::apply_patches(
                    state, user_id, &scope, input,
                )
                .await?,
            )
            .map_err(AppError::from)
        }
        "get_generation_task_summary" | "wait_generation_task" => {
            let input = parse_arguments::<
                crate::actions::agent_domains::content_optimization::GenerationTaskSummaryInput,
            >(arguments, &command)?;
            serde_json::to_value(
                crate::actions::agent_domains::content_optimization::generation_task_summary(
                    state, user_id, &scope, input,
                )
                .await?,
            )
            .map_err(AppError::from)
        }
        "start_visual_plan_prompt_generation" => {
            let input = parse_arguments::<HostInput<StartVisualPlanPromptGenerationInput>>(
                arguments, &command,
            )?
            .input;
            let origin = host_workflow_origin(run_id, execution_id, lease_token)?;
            serde_json::to_value(
                crate::actions::chapter_visual_plan_records::start_visual_plan_prompt_generation_with_origin(
                    state, user_id, input, Some(&origin),
                )
                .await
                .map_err(|error| AppError::InvalidArgument(error.to_string()))?,
            )
            .map_err(AppError::from)
        }
        "start_image_generation" => {
            let input =
                parse_arguments::<HostInput<StartImageGenerationInput>>(arguments, &command)?.input;
            let origin = host_workflow_origin(run_id, execution_id, lease_token)?;
            serde_json::to_value(
                crate::actions::image_generation::start_image_generation_with_origin(
                    state,
                    user_id,
                    input,
                    Some(&origin),
                )
                .await
                .map_err(|error| AppError::InvalidArgument(error.to_string()))?,
            )
            .map_err(AppError::from)
        }
        "run_canvas_graph" => {
            let input =
                parse_arguments::<HostInput<RunCanvasGraphInput>>(arguments, &command)?.input;
            let origin = host_workflow_origin(run_id, execution_id, lease_token)?;
            serde_json::to_value(
                crate::actions::agent_domains::canvas::run_graph(
                    state, user_id, &scope, input, &origin,
                )
                .await?,
            )
            .map_err(AppError::from)
        }
        "run_canvas_node" => {
            let input =
                parse_arguments::<HostInput<RunCanvasNodeInput>>(arguments, &command)?.input;
            let origin = host_workflow_origin(run_id, execution_id, lease_token)?;
            serde_json::to_value(
                crate::actions::agent_domains::canvas::run_node(
                    state, user_id, &scope, input, &origin,
                )
                .await?,
            )
            .map_err(AppError::from)
        }
        "wait_workflow_run" => {
            let input = parse_arguments::<
                HostInput<a4n_api_contract::workflow::GetWorkflowRunInput>,
            >(arguments, &command)?
            .input;
            serde_json::to_value(
                crate::actions::agent_domains::canvas::get_workflow_run(
                    state, user_id, &scope, input,
                )
                .await?,
            )
            .map_err(AppError::from)
        }
        _ => Err(AppError::NotFound(format!(
            "未知 Agent synthetic Host command: {command}"
        ))),
    }
}

fn host_workflow_origin(
    run_id: i64,
    execution_id: Option<i64>,
    lease_token: String,
) -> Result<AgentWorkflowOrigin, AppError> {
    Ok(AgentWorkflowOrigin {
        run_id,
        execution_id: execution_id.ok_or_else(|| {
            AppError::InvalidArgument("Agent 启动 command 缺少 execution_id".into())
        })?,
        lease_token,
    })
}

pub(super) async fn ensure_argument_resource_scope(
    state: &AppState,
    user_id: i64,
    scope: &AgentScope,
    arguments: &Value,
) -> Result<(), AppError> {
    let Some(project_id) = scope.project_id else {
        return Ok(());
    };
    // A project-bound Agent may receive a chapter-only command. Verify the
    // relationship from the chapter table instead of trusting the argument
    // name or allowing a same-shaped id from another project.
    let mut chapter_ids = Vec::new();
    let mut project_ids = Vec::new();
    let mut source_chapter_ids = Vec::new();
    a4n_agent_runtime_core::collect_argument_chapter_targets(
        arguments,
        &mut chapter_ids,
        &mut source_chapter_ids,
    );
    collect_scope_ids(arguments, &mut project_ids, &mut Vec::new());
    if chapter_ids.is_empty() && source_chapter_ids.is_empty() {
        return Ok(());
    }
    for requested_project in project_ids {
        ensure_project_scope(scope, requested_project)?;
    }
    state
        .agent_resource_access_application()
        .verify_chapters_in_project(user_id, project_id, &chapter_ids, &source_chapter_ids)
        .await
}

async fn locate_writing_target(
    state: &AppState,
    user_id: i64,
    scope: &AgentScope,
    input: LocateWritingTargetInput,
) -> Result<WritingTargetView, AppError> {
    let project_id = match input.project_id.or(scope.project_id) {
        Some(project_id) => {
            ensure_project_scope(scope, project_id)?;
            project_id
        }
        None => {
            crate::actions::project_records::list_projects(
                state,
                user_id,
                1,
                1,
                Some("text"),
                None,
                None,
            )
            .await
            .map_err(AppError::InvalidArgument)?
            .items
            .into_iter()
            .next()
            .ok_or_else(|| AppError::NotFound("没有可访问的写作项目".into()))?
            .id
        }
    };
    ensure_project_scope(scope, project_id)?;
    let project = crate::actions::project_records::get_project_summary(state, user_id, project_id)
        .await
        .map_err(AppError::InvalidArgument)?;
    let chapters =
        crate::actions::chapter_content::list_chapters(state, user_id, project_id).await?;
    let explicit_chapter_id = input.chapter_id.or(scope.chapter_id);
    let chapter = match explicit_chapter_id {
        Some(chapter_id) => {
            ensure_chapter_scope(scope, chapter_id)?;
            chapters
                .into_iter()
                .find(|chapter| chapter.id == chapter_id)
                .ok_or_else(|| {
                    AppError::NotFound(format!("项目 {project_id} 中不存在章节 {chapter_id}"))
                })?
        }
        None => chapters
            .into_iter()
            .filter(|chapter| input.include_empty || !chapter.content.trim().is_empty())
            .max_by_key(|chapter| {
                (
                    chapter.updated_at.clone(),
                    chapter.chapter_number,
                    chapter.id,
                )
            })
            .ok_or_else(|| AppError::NotFound("写作项目中没有符合条件的章节".into()))?,
    };
    let content_hash = a4n_domain::source_text_hash(&chapter.content);
    let selection_reason = if explicit_chapter_id.is_some() {
        "使用显式指定或 Agent scope 绑定的章节"
    } else if input.project_id.is_some() || scope.project_id.is_some() {
        "在指定项目中按更新时间、章节号选择最新章节"
    } else {
        "选择最近更新的写作项目，并按更新时间、章节号选择最新章节"
    };
    Ok(WritingTargetView {
        project: a4n_api_contract::agent::AgentResourceRef {
            kind: "project".into(),
            id: project.id.to_string(),
            label: Some(project.title),
            revision: Some(project.updated_at),
            hash: None,
        },
        chapter: a4n_api_contract::agent::AgentResourceRef {
            kind: "chapter".into(),
            id: chapter.id.to_string(),
            label: chapter.title.clone(),
            revision: Some(format!("live:{}:{content_hash}", chapter.id)),
            hash: Some(content_hash.clone()),
        },
        chapter_number: Some(chapter.chapter_number),
        content_revision: Some(format!("live:{}:{content_hash}", chapter.id)),
        content_hash: Some(content_hash),
        selection_reason: selection_reason.into(),
    })
}
