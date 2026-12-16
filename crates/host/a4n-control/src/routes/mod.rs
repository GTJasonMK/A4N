mod agent_runtime;
pub(crate) mod agents;
mod auth;
mod commands;
mod error;
mod generation;
mod media;
mod meta;
pub(crate) mod page_sessions;
mod temp_media;
mod visual_plan_events;

pub use commands::{
    dispatch_agent_host_command, dispatch_agent_host_command_value, dispatch_runtime_command_value,
};
pub use generation::dispatch_generation_start;

use crate::state::ServerState;
use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{get, patch, post};
use error::ApiError;

use a4n_api_contract::command_manifest::COMMAND_BODY_LIMIT_BYTES;
const TEMP_MEDIA_BODY_LIMIT_BYTES: usize = 32 * 1024 * 1024;

fn validate_positive_id(value: Option<i64>, field: &str) -> Result<(), ApiError> {
    if value.is_some_and(|value| value <= 0) {
        return Err(ApiError::bad_request(format!("{field} 必须是正整数")));
    }
    Ok(())
}

pub fn api_router(state: ServerState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/visual-plan-edits", get(visual_plan_events::events))
        .route("/meta", get(meta::get))
        .route("/meta/commands", get(meta::commands))
        .route("/meta/commands/{command}", get(meta::command))
        .route("/meta/packages", get(meta::packages))
        .route("/meta/frontend-modules", get(meta::frontend_modules))
        .route(
            "/capability-modules/{module_id}",
            get(meta::frontend_module_file),
        )
        .route("/agents", get(agents::list).post(agents::register))
        .route(
            "/agents/{agent_id}",
            patch(agents::update).delete(agents::unregister),
        )
        .route("/agents/{agent_id}/heartbeat", post(agents::update))
        .route("/agents/events", get(agents::events))
        .route(
            "/agent-threads",
            get(agent_runtime::list_threads).post(agent_runtime::create_thread),
        )
        .route(
            "/agent-threads/default",
            post(agent_runtime::ensure_main_thread),
        )
        .route(
            "/agent-threads/{thread_id}",
            get(agent_runtime::show_thread).patch(agent_runtime::update_thread),
        )
        .route(
            "/agent-threads/{thread_id}/fork",
            post(agent_runtime::fork_thread),
        )
        .route(
            "/agent-threads/{thread_id}/archive",
            post(agent_runtime::archive_thread),
        )
        .route(
            "/agent-threads/{thread_id}/messages",
            get(agent_runtime::list_messages).post(agent_runtime::send_message),
        )
        .route(
            "/agent-threads/{thread_id}/events",
            get(agent_runtime::events),
        )
        .route(
            "/agent-runs/{run_id}/control",
            post(agent_runtime::control_run),
        )
        .route("/agent-runs/{run_id}", get(agent_runtime::show_run))
        .route(
            "/agent-runs/{parent_run_id}/children",
            post(agent_runtime::spawn_agent),
        )
        .route(
            "/agent-delegations/{delegation_id}/messages",
            post(agent_runtime::send_message_to_child),
        )
        .route(
            "/agent-delegations/{delegation_id}/control",
            post(agent_runtime::control_child_agent),
        )
        .route("/agent-tools", get(agent_runtime::search_tools))
        .route("/agent-tools/{name}", get(agent_runtime::describe_tool))
        .route(
            "/agent-memories",
            get(agent_runtime::list_memories).post(agent_runtime::create_memory),
        )
        .route(
            "/agent-memories/{memory_id}/retract",
            post(agent_runtime::retract_memory),
        )
        .route(
            "/agent-approvals/{approval_id}",
            post(agent_runtime::resolve_approval),
        )
        .route(
            "/ui-sessions",
            get(page_sessions::list).post(page_sessions::create),
        )
        .route("/ui-sessions/events", get(page_sessions::events))
        .route("/ui-sessions/{session_id}", get(page_sessions::get))
        .route(
            "/ui-sessions/{session_id}/authorize",
            post(page_sessions::authorize),
        )
        .route(
            "/ui-sessions/{session_id}/attach",
            post(page_sessions::attach),
        )
        .route("/ui-sessions/attach", post(page_sessions::attach_by_code))
        .route(
            "/ui-sessions/{session_id}/commands",
            get(page_sessions::commands),
        )
        .route(
            "/ui-sessions/{session_id}/context",
            patch(page_sessions::context),
        )
        .route(
            "/ui-sessions/{session_id}/heartbeat",
            post(page_sessions::heartbeat),
        )
        .route(
            "/ui-sessions/{session_id}/operations",
            post(page_sessions::start_operation),
        )
        .route(
            "/ui-sessions/{session_id}/operations/{operation_id}",
            patch(page_sessions::update_operation),
        )
        .route(
            "/ui-sessions/{session_id}/navigate",
            post(page_sessions::navigate),
        )
        .route(
            "/ui-sessions/{session_id}/control/{action}",
            post(page_sessions::control),
        )
        .route(
            "/commands/{cmd}",
            post(commands::invoke).layer(DefaultBodyLimit::max(COMMAND_BODY_LIMIT_BYTES)),
        )
        .route("/generation-tasks/chapter", post(generation::start_chapter))
        .route(
            "/generation-tasks/shooting-script",
            post(generation::start_shooting_script),
        )
        .route(
            "/generation-tasks/inspiration",
            post(generation::start_inspiration),
        )
        .route(
            "/generation-tasks/blueprint",
            post(generation::start_blueprint),
        )
        .route(
            "/generation-tasks/blueprint-refinement",
            post(generation::start_blueprint_refinement),
        )
        .route("/generation-tasks/outline", post(generation::start_outline))
        .route(
            "/generation-tasks/portrait",
            post(generation::start_portrait),
        )
        .route("/generation-tasks/image", post(generation::start_image))
        .route(
            "/generation-tasks/director-prompt",
            post(generation::start_director_prompt),
        )
        .route(
            "/generation-tasks/video",
            post(generation::start_video).layer(DefaultBodyLimit::max(
                a4n_api_contract::video::VIDEO_GENERATION_BODY_LIMIT_BYTES,
            )),
        )
        .route(
            "/generation-tasks/optimize-chat",
            post(generation::start_optimize_chat),
        )
        .route(
            "/generation-tasks/optimize-analysis",
            post(generation::start_optimize_analysis),
        )
        .route(
            "/generation-tasks/optimize-patch",
            post(generation::start_optimize_patch),
        )
        .route(
            "/generation-tasks/{task_id}/events",
            get(generation::events),
        )
        .route(
            "/generation-tasks/{task_id}/snapshot",
            get(generation::snapshot),
        )
        .route(
            "/generation-tasks/{task_id}/cancel",
            post(generation::cancel),
        )
        .route("/generation-tasks/active", get(generation::active))
        .route("/generation-tasks/history", get(generation::history))
        .route("/generation-tasks/{task_id}", get(generation::task))
        .route("/media", get(media::serve))
        .route(
            "/temp-media",
            post(temp_media::upload).layer(DefaultBodyLimit::max(TEMP_MEDIA_BODY_LIMIT_BYTES)),
        )
        .route(
            "/temp-media/{file_name}",
            get(temp_media::serve).delete(temp_media::delete),
        )
        .with_state(state)
}

pub fn internal_router(state: ServerState) -> Router {
    Router::new()
        .route("/agent/claim", post(agent_runtime::claim_worker))
        .route("/agent/context", post(agent_runtime::load_agent_context))
        .route(
            "/agent/recovery",
            post(agent_runtime::mark_agent_worker_recovery_required),
        )
        .route("/agent/failure", post(agent_runtime::fail_agent_worker_run))
        .route(
            "/agent/completion",
            post(agent_runtime::complete_agent_worker_run),
        )
        .route("/agent/command", post(agent_runtime::command))
        .route(
            "/agent/package",
            get(agent_runtime::agent_package_execution_enabled),
        )
        .route(
            "/agent/generation/cancel",
            post(agent_runtime::cancel_agent_generation),
        )
        .route(
            "/agent/workflow/cancel",
            post(agent_runtime::cancel_agent_workflow),
        )
        .route("/agent/wait", post(agent_runtime::read_agent_wait))
        .route(
            "/agent/llm/capabilities",
            post(agent_runtime::agent_llm_capabilities),
        )
        .route("/agent/llm/chat", post(agent_runtime::agent_chat))
        .route(
            "/agent/llm/prepare",
            post(agent_runtime::prepare_agent_chat),
        )
        .route(
            "/agent/editor/project",
            post(agent_runtime::project_agent_editor),
        )
        .with_state(state)
}

async fn health() -> &'static str {
    "ok"
}
