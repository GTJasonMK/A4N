mod delegation;
mod generation_binding;
mod host_state;
mod memory;
mod responses;
mod runs;
mod skills;
mod task_wait;
mod threads;
mod tools;
mod workflow_accounting;

use std::{net::SocketAddr, sync::Arc};

use a4n_agent_application::agent::AgentApplication;
use a4n_agent_runtime_contract::AgentWorkerToolReadApplicationPort;
use a4n_agent_runtime_contract::{
    AGENT_APPROVAL_RESOLVE_OPERATION, AGENT_DELEGATION_REVIEW_OPERATION,
    AGENT_DELEGATION_SPAWN_OPERATION, AGENT_EVENT_LIST_OPERATION,
    AGENT_EXTERNAL_TASK_WAIT_READ_OPERATION, AGENT_GENERATION_CANCEL_READ_OPERATION,
    AGENT_MEMORY_CREATE_OPERATION, AGENT_MEMORY_LIST_OPERATION, AGENT_MEMORY_RETRACT_OPERATION,
    AGENT_RUN_CONTROL_CHILD_OPERATION, AGENT_RUN_CONTROL_OPERATION, AGENT_RUN_SEND_CHILD_OPERATION,
    AGENT_RUN_SEND_OPERATION, AGENT_RUN_SHOW_OPERATION, AGENT_SKILL_LOAD_OPERATION,
    AGENT_SKILL_SEARCH_OPERATION, AGENT_SKILL_SETTINGS_LIST_OPERATION,
    AGENT_SKILL_SETTINGS_UPDATE_OPERATION, AGENT_THREAD_ARCHIVE_OPERATION,
    AGENT_THREAD_CREATE_OPERATION, AGENT_THREAD_ENSURE_MAIN_OPERATION, AGENT_THREAD_FORK_OPERATION,
    AGENT_THREAD_LIST_OPERATION, AGENT_THREAD_MESSAGES_OPERATION, AGENT_THREAD_SHOW_OPERATION,
    AGENT_THREAD_UPDATE_OPERATION, AGENT_TOOL_DESCRIBE_OPERATION, AGENT_TOOL_SEARCH_OPERATION,
    AGENT_WORKER_ID, AGENT_WORKFLOW_CANCEL_READ_OPERATION,
};
use a4n_api_contract::agent::{
    AgentApprovalApplicationPort, AgentDelegationApplicationPort, AgentEventReadApplicationPort,
    AgentMemoryMutationApplicationPort, AgentMemoryReadApplicationPort,
    AgentRunMutationApplicationPort, AgentRunReadApplicationPort, AgentSkillApplicationPort,
    AgentThreadMutationApplicationPort, AgentThreadReadApplicationPort,
};
use a4n_error::AppError;
use a4n_worker_contract::{
    AGENT_WORKER_AUTH_HEADER, WORKER_CAPABILITIES_PATH, WORKER_HEALTH_PATH, WORKER_SCHEMA_VERSION,
    WorkerCapabilities, WorkerCapability, WorkerEnvelope, WorkerHealth, WorkerHealthStatus,
};
use anyhow::anyhow;
use axum::{
    Json, Router,
    extract::State,
    http::HeaderMap,
    response::{IntoResponse, Response},
    routing::get,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use tokio::{net::TcpListener, sync::oneshot};

use self::responses::{WorkerFailure, app_error_failure, completed, failed, unauthorized};

const WORKER_ADDR_ENV: &str = "A4N_AGENT_WORKER_ADDR";
const HEALTH_PATH: &str = WORKER_HEALTH_PATH;
const CAPABILITIES_PATH: &str = WORKER_CAPABILITIES_PATH;

include!(concat!(env!("OUT_DIR"), "/agent_capabilities.rs"));

#[derive(Clone)]
struct HealthState {
    worker_id: Arc<str>,
    auth_token: Arc<str>,
    application: Arc<AgentApplication>,
    runtime: Arc<a4n_agent_runtime::AgentRuntimeState>,
}

pub(crate) fn router(
    worker_id: String,
    auth_token: String,
    application: Arc<AgentApplication>,
    runtime: Arc<a4n_agent_runtime::AgentRuntimeState>,
) -> Router {
    Router::new()
        .route(
            "/v1/commands/agent.host.state",
            axum::routing::post(host_state::request),
        )
        .route(
            "/v1/commands/agent.generation.bind",
            axum::routing::post(generation_binding::bind_generation),
        )
        .route(
            "/v1/commands/agent.generation.cancel.read",
            axum::routing::post(task_wait::generation_cancel_candidate),
        )
        .route(
            "/v1/commands/agent.workflow.cancel.read",
            axum::routing::post(task_wait::workflow_cancel_candidate),
        )
        .route(
            "/v1/commands/agent.external_task_wait.read",
            axum::routing::post(task_wait::external_task_wait),
        )
        .route(
            "/v1/commands/agent.workflow.bind",
            axum::routing::post(workflow_accounting::bind_workflow),
        )
        .route(
            "/v1/commands/agent.workflow.node",
            axum::routing::post(workflow_accounting::record_node),
        )
        .route(
            "/v1/commands/agent.model.prepare",
            axum::routing::post(workflow_accounting::prepare_model),
        )
        .route(
            "/v1/commands/agent.model.record",
            axum::routing::post(workflow_accounting::record_model),
        )
        .route(HEALTH_PATH, get(healthz))
        .route(CAPABILITIES_PATH, get(capabilities))
        .route(
            "/v1/commands/agent.thread.ensure_main",
            axum::routing::post(threads::ensure_main_thread),
        )
        .route(
            "/v1/commands/agent.thread.create",
            axum::routing::post(threads::create_thread),
        )
        .route(
            "/v1/commands/agent.thread.fork",
            axum::routing::post(threads::fork_thread),
        )
        .route(
            "/v1/commands/agent.thread.update",
            axum::routing::post(threads::update_thread),
        )
        .route(
            "/v1/commands/agent.thread.archive",
            axum::routing::post(threads::archive_thread),
        )
        .route(
            "/v1/commands/agent.thread.list",
            axum::routing::post(threads::list_threads),
        )
        .route(
            "/v1/commands/agent.thread.show",
            axum::routing::post(threads::show_thread),
        )
        .route(
            "/v1/commands/agent.thread.messages",
            axum::routing::post(threads::list_messages),
        )
        .route(
            "/v1/commands/agent.run.show",
            axum::routing::post(runs::show_run),
        )
        .route(
            "/v1/commands/agent.event.list",
            axum::routing::post(runs::list_events),
        )
        .route(
            "/v1/commands/agent.memory.list",
            axum::routing::post(memory::list_memories),
        )
        .route(
            "/v1/commands/agent.memory.create",
            axum::routing::post(memory::create_memory),
        )
        .route(
            "/v1/commands/agent.memory.retract",
            axum::routing::post(memory::retract_memory),
        )
        .route(
            "/v1/commands/agent.approval.resolve",
            axum::routing::post(resolve_approval),
        )
        .route(
            "/v1/commands/agent.delegation.spawn",
            axum::routing::post(delegation::spawn_delegation),
        )
        .route(
            "/v1/commands/agent.delegation.review",
            axum::routing::post(delegation::review_delegation),
        )
        .route(
            "/v1/commands/agent.skill.settings.list",
            axum::routing::post(skills::list_skill_settings),
        )
        .route(
            "/v1/commands/agent.skill.settings.update",
            axum::routing::post(skills::update_skill_configuration),
        )
        .route(
            "/v1/commands/agent.skill.search",
            axum::routing::post(skills::search_skills),
        )
        .route(
            "/v1/commands/agent.skill.load",
            axum::routing::post(skills::load_skill),
        )
        .route(
            "/v1/commands/agent.tool.search",
            axum::routing::post(tools::search_tools),
        )
        .route(
            "/v1/commands/agent.tool.describe",
            axum::routing::post(tools::describe_tool),
        )
        .route(
            "/v1/commands/agent.run.send",
            axum::routing::post(runs::send_message),
        )
        .route(
            "/v1/commands/agent.run.control",
            axum::routing::post(runs::control_run),
        )
        .route(
            "/v1/commands/agent.run.send_child",
            axum::routing::post(runs::send_message_to_child),
        )
        .route(
            "/v1/commands/agent.run.control_child",
            axum::routing::post(runs::control_child),
        )
        .with_state(HealthState {
            worker_id: Arc::<str>::from(worker_id),
            auth_token: Arc::<str>::from(auth_token),
            application,
            runtime,
        })
}

pub(crate) async fn serve(
    listener: TcpListener,
    router: Router,
    shutdown: oneshot::Receiver<()>,
) -> anyhow::Result<()> {
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            let _ = shutdown.await;
        })
        .await
        .map_err(anyhow::Error::from)
}

async fn resolve_approval(
    State(state): State<HealthState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<Value>>,
) -> Response {
    user_command(
        &state,
        &headers,
        request,
        AGENT_APPROVAL_RESOLVE_OPERATION,
        |app, user_id, payload| async move {
            app.resolve_approval(user_id, decode_payload(payload)?)
                .await
        },
    )
    .await
}

async fn user_command<O, F, Fut>(
    state: &HealthState,
    headers: &HeaderMap,
    request: WorkerEnvelope<Value>,
    operation: &str,
    command: F,
) -> Response
where
    O: Serialize,
    F: FnOnce(Arc<AgentApplication>, i64, Value) -> Fut,
    Fut: std::future::Future<Output = Result<O, AppError>>,
{
    if !state.authorized(headers) {
        return unauthorized();
    }
    let response = match validate_user_request(&request, operation) {
        Ok(user_id) => {
            match command(state.application.clone(), user_id, request.payload.clone()).await {
                Ok(payload) => completed(&request, payload),
                Err(error) => failed(&request, app_error_failure(error)),
            }
        }
        Err(error) => failed(&request, error),
    };
    Json(response).into_response()
}

async fn service_command<O, F, Fut>(
    state: &HealthState,
    headers: &HeaderMap,
    request: WorkerEnvelope<Value>,
    operation: &str,
    command: F,
) -> Response
where
    O: Serialize,
    F: FnOnce(Arc<AgentApplication>, Value) -> Fut,
    Fut: std::future::Future<Output = Result<O, AppError>>,
{
    if !state.authorized(headers) {
        return unauthorized();
    }
    let validate = request
        .validate_worker_command(operation, AGENT_WORKER_ID, "agent worker")
        .and_then(|()| {
            if request.principal.kind != a4n_worker_contract::WorkerPrincipalKind::Service
                || request.principal.subject != "runtime"
            {
                return Err(WorkerFailure::unauthorized(
                    "Agent internal operations require the Host service principal",
                ));
            }
            Ok(())
        });
    let response = match validate {
        Ok(()) => match command(state.application.clone(), request.payload.clone()).await {
            Ok(payload) => completed(&request, payload),
            Err(error) => failed(&request, app_error_failure(error)),
        },
        Err(error) => failed(&request, error),
    };
    Json(response).into_response()
}

fn validate_user_request(
    request: &WorkerEnvelope<Value>,
    operation: &str,
) -> Result<i64, WorkerFailure> {
    request.validate_worker_command(operation, "agent-worker", "agent worker")?;
    request.principal.require_user_id()
}

fn decode_payload<T: DeserializeOwned>(payload: Value) -> Result<T, AppError> {
    serde_json::from_value(payload).map_err(|error| AppError::InvalidArgument(error.to_string()))
}

pub(crate) fn bind_addr(control_addr: SocketAddr) -> anyhow::Result<SocketAddr> {
    let configured = a4n_config::optional_non_empty_env_string(WORKER_ADDR_ENV)?;
    parse_bind_addr(configured.as_deref(), control_addr)
}

fn parse_bind_addr(
    configured: Option<&str>,
    control_addr: SocketAddr,
) -> anyhow::Result<SocketAddr> {
    let address = match configured {
        Some(value) => value
            .parse::<SocketAddr>()
            .map_err(|error| anyhow!("{WORKER_ADDR_ENV} 无效: {error}"))?,
        None => {
            let port = control_addr
                .port()
                .checked_add(1)
                .filter(|port| *port != 0)
                .unwrap_or(18080);
            SocketAddr::from(([127, 0, 0, 1], port))
        }
    };
    if !address.ip().is_loopback() {
        return Err(anyhow!("{WORKER_ADDR_ENV} 必须绑定 loopback 地址"));
    }
    if address.port() == 0 {
        return Err(anyhow!("{WORKER_ADDR_ENV} 不允许使用端口 0"));
    }
    Ok(address)
}

async fn healthz(State(state): State<HealthState>, headers: HeaderMap) -> Response {
    if !state.authorized(&headers) {
        return unauthorized();
    }
    Json(WorkerHealth {
        schema_version: WORKER_SCHEMA_VERSION,
        worker_id: state.worker_id.to_string(),
        status: WorkerHealthStatus::Healthy,
        version: env!("CARGO_PKG_VERSION").to_string(),
    })
    .into_response()
}

async fn capabilities(State(state): State<HealthState>, headers: HeaderMap) -> Response {
    if !state.authorized(&headers) {
        return unauthorized();
    }
    Json(WorkerCapabilities {
        schema_version: WORKER_SCHEMA_VERSION,
        worker_id: state.worker_id.to_string(),
        capabilities: AGENT_CAPABILITIES
            .iter()
            .map(|&name| WorkerCapability {
                name: name.into(),
                version: AGENT_CAPABILITY_VERSION.into(),
                enabled: true,
            })
            .collect(),
    })
    .into_response()
}

impl HealthState {
    fn authorized(&self, headers: &HeaderMap) -> bool {
        a4n_worker_runtime::worker_token_authorized(
            headers,
            AGENT_WORKER_AUTH_HEADER,
            self.auth_token.as_bytes(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use a4n_agent_runtime_contract::{
        AGENT_GENERATION_BIND_OPERATION, AGENT_MODEL_PREPARE_OPERATION,
        AGENT_MODEL_RECORD_OPERATION, AGENT_WORKFLOW_BIND_OPERATION, AGENT_WORKFLOW_NODE_OPERATION,
    };
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use serde_json::Value;
    use std::time::Duration;
    use tokio::time::timeout;
    use tower::ServiceExt;

    const WORKER_ID: &str = "agent-test-worker";
    const TOKEN: &str = "agent-test-token";

    async fn request(router: Router, path: &str, token: Option<&str>) -> axum::response::Response {
        let mut request = Request::get(path).body(Body::empty()).unwrap();
        if let Some(token) = token {
            request.headers_mut().insert(
                AGENT_WORKER_AUTH_HEADER,
                token
                    .parse()
                    .expect("test token must be a valid header value"),
            );
        }
        router
            .oneshot(request)
            .await
            .expect("router should respond")
    }

    async fn json_body(response: axum::response::Response) -> Value {
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body should be readable");
        serde_json::from_slice(&body).expect("response should be JSON")
    }

    fn test_router() -> Router {
        let application = Arc::new(AgentApplication::new(a4n_db::DbHandle::new(Arc::new(
            sea_orm::DatabaseConnection::Disconnected,
        ))));
        let host = Arc::new(
            crate::host::HttpAgentRuntimeHost::new(
                "127.0.0.1:1".parse().unwrap(),
                TOKEN,
                application.clone(),
            )
            .unwrap(),
        );
        let runtime = Arc::new(a4n_agent_runtime::AgentRuntimeState::new(host));
        router(WORKER_ID.into(), TOKEN.into(), application, runtime)
    }

    #[tokio::test]
    async fn internal_operations_require_host_token_service_principal_and_valid_payload() {
        use a4n_worker_contract::{WorkerLease, WorkerPrincipal, WorkerPrincipalKind};
        for operation in [
            a4n_agent_runtime_contract::AGENT_HOST_STATE_OPERATION,
            AGENT_GENERATION_BIND_OPERATION,
            AGENT_EXTERNAL_TASK_WAIT_READ_OPERATION,
            AGENT_GENERATION_CANCEL_READ_OPERATION,
            AGENT_WORKFLOW_CANCEL_READ_OPERATION,
            AGENT_WORKFLOW_NODE_OPERATION,
            AGENT_WORKFLOW_BIND_OPERATION,
            AGENT_MODEL_PREPARE_OPERATION,
            AGENT_MODEL_RECORD_OPERATION,
        ] {
            for (token, kind, subject, payload, expected_status, expected_code) in [
                (
                    None,
                    WorkerPrincipalKind::Service,
                    "runtime",
                    serde_json::json!({}),
                    StatusCode::UNAUTHORIZED,
                    None,
                ),
                (
                    Some(TOKEN),
                    WorkerPrincipalKind::User,
                    "1",
                    serde_json::json!({}),
                    StatusCode::OK,
                    Some("unauthorized"),
                ),
                (
                    Some(TOKEN),
                    WorkerPrincipalKind::Service,
                    "other",
                    serde_json::json!({}),
                    StatusCode::OK,
                    Some("unauthorized"),
                ),
                (
                    Some(TOKEN),
                    WorkerPrincipalKind::Service,
                    "runtime",
                    serde_json::json!({"unknown": true}),
                    StatusCode::OK,
                    Some("invalid_request"),
                ),
            ] {
                let envelope = WorkerEnvelope {
                    schema_version: WORKER_SCHEMA_VERSION,
                    request_id: "accounting".into(),
                    trace_id: "accounting".into(),
                    principal: WorkerPrincipal {
                        kind,
                        subject: subject.into(),
                    },
                    operation_id: operation.into(),
                    idempotency_key: "accounting".into(),
                    project_id: None,
                    root_project_id: None,
                    target_revision: None,
                    runtime_config_snapshot_ref: None,
                    lease: WorkerLease::control_request("agent-worker"),
                    payload,
                };
                let mut request = Request::post(format!("/v1/commands/{operation}"))
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_vec(&envelope).unwrap()))
                    .unwrap();
                if let Some(token) = token {
                    request
                        .headers_mut()
                        .insert(AGENT_WORKER_AUTH_HEADER, token.parse().unwrap());
                }
                let response = test_router().oneshot(request).await.unwrap();
                assert_eq!(response.status(), expected_status);
                if let Some(code) = expected_code {
                    let value = json_body(response).await;
                    assert_eq!(value["error"]["code"], code, "{value}");
                }
            }
        }
    }

    #[tokio::test]
    async fn health_and_capabilities_require_the_worker_token() {
        for path in [HEALTH_PATH, CAPABILITIES_PATH] {
            assert_eq!(
                request(test_router(), path, None).await.status(),
                StatusCode::UNAUTHORIZED
            );
            assert_eq!(
                request(test_router(), path, Some("wrong-token"))
                    .await
                    .status(),
                StatusCode::UNAUTHORIZED
            );
            assert_eq!(
                request(test_router(), path, Some(TOKEN)).await.status(),
                StatusCode::OK
            );
        }
    }

    #[tokio::test]
    async fn health_reports_ready_worker_schema_without_sidecar_fields() {
        let value = json_body(request(test_router(), HEALTH_PATH, Some(TOKEN)).await).await;
        assert_eq!(value["worker_id"], WORKER_ID);
        assert_eq!(value["status"], "healthy");
        assert_eq!(value["schema_version"], WORKER_SCHEMA_VERSION);
        assert_eq!(value["version"], env!("CARGO_PKG_VERSION"));
        assert!(value.get("service").is_none());
        let decoded: WorkerHealth = serde_json::from_value(value).expect("health contract");
        decoded.validate().expect("health contract should validate");
    }

    #[tokio::test]
    async fn capabilities_report_worker_operations_and_schema() {
        let value = json_body(request(test_router(), CAPABILITIES_PATH, Some(TOKEN)).await).await;
        assert_eq!(value["worker_id"], WORKER_ID);
        assert_eq!(value["schema_version"], WORKER_SCHEMA_VERSION);
        assert!(value.get("capability_version").is_none());
        let decoded: WorkerCapabilities =
            serde_json::from_value(value).expect("capabilities contract");
        let catalog =
            a4n_process_catalog::stateful_worker_catalog_entry_ref("agent-worker").unwrap();
        assert_eq!(
            decoded
                .capabilities
                .iter()
                .map(|item| item.name.as_str())
                .collect::<Vec<_>>(),
            catalog
                .capabilities
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
        );
        assert!(
            decoded
                .capabilities
                .iter()
                .all(|item| item.enabled && item.version == catalog.capability_version)
        );
        decoded
            .validate()
            .expect("capabilities contract should validate");
    }

    #[test]
    fn bind_address_defaults_to_loopback_after_control() {
        let control = "127.0.0.1:18080".parse().unwrap();
        assert_eq!(
            parse_bind_addr(None, control).unwrap(),
            "127.0.0.1:18081".parse().unwrap()
        );
    }

    #[test]
    fn bind_address_rejects_non_loopback_and_zero_port() {
        let control = "127.0.0.1:18080".parse().unwrap();
        assert!(parse_bind_addr(Some("0.0.0.0:18081"), control).is_err());
        assert!(parse_bind_addr(Some("127.0.0.1:0"), control).is_err());
        assert!(parse_bind_addr(Some("not-an-address"), control).is_err());
    }

    #[tokio::test]
    async fn health_server_exits_after_graceful_shutdown_signal() {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("test listener should bind");
        let (shutdown, receiver) = oneshot::channel();
        let task = tokio::spawn(serve(listener, test_router(), receiver));
        shutdown.send(()).expect("server should still be running");
        timeout(Duration::from_secs(1), task)
            .await
            .expect("server should stop promptly")
            .expect("server task should join")
            .expect("server should shut down cleanly");
    }
}
