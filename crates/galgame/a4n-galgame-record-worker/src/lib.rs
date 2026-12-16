use std::{path::PathBuf, sync::Arc};

use a4n_api_contract::{
    command_manifest::COMMAND_BODY_LIMIT_BYTES, galgame::GalgameStoryGraphMutationApplicationPort,
};
use a4n_db::DbHandle;
use a4n_domain::collaboration::ProjectAccessRole;
use a4n_error::AppError;
use a4n_galgame_host_contract::GALGAME_ASSET_GENERATE_OPERATION;
use a4n_galgame_host_contract::records::{
    GALGAME_RECORD_CAPABILITY, GALGAME_RECORD_CONTRACT_VERSION, GALGAME_RECORD_OPERATION,
    GALGAME_RECORD_WORKER_ID, GalgameRecordCommand, GalgameRecordInput,
};
use a4n_worker_contract::{
    WORKER_CAPABILITIES_PATH, WORKER_HEALTH_PATH, WORKER_SCHEMA_VERSION, WorkerCapabilities,
    WorkerCapability, WorkerEnvelope, WorkerHealth, WorkerHealthStatus,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};

mod asset_generation;
mod asset_generation_stream;
mod asset_plan;
mod branch_plan;
mod media_records;
mod pipeline_execution;
mod pipeline_preview;
mod pipeline_stream;
mod script;
mod source_sync;
mod story;
mod webgal_export;
mod webgal_export_rules;

#[derive(Clone)]
struct GalgameRecordWorker {
    database: DbHandle,
    data_dir: Arc<PathBuf>,
    token: Arc<str>,
}

impl GalgameRecordWorker {
    fn authorized(&self, headers: &HeaderMap) -> bool {
        a4n_worker_runtime::worker_token_authorized(
            headers,
            a4n_worker_contract::worker_auth_header(GALGAME_RECORD_WORKER_ID),
            self.token.as_bytes(),
        )
    }

    async fn verify_project_access(
        &self,
        user_id: i64,
        project_id: i64,
        role: ProjectAccessRole,
    ) -> Result<(), AppError> {
        a4n_db::collaboration::verify_project_permission(
            self.database.executor(),
            project_id,
            user_id,
            role,
        )
        .await?;
        Ok(())
    }
}

pub fn run() -> anyhow::Result<()> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(async_main())
}

async fn async_main() -> anyhow::Result<()> {
    a4n_worker_runtime::init_worker_tracing();
    let database_url = a4n_config::required_non_empty_env_string("A4N_DATABASE_URL")?;
    a4n_config::validate_postgres_database_url("A4N_DATABASE_URL", &database_url)?;
    let addr = a4n_config::worker_listen_addr("A4N_GALGAME_RECORD_WORKER_ADDR", "127.0.0.1:47680")?;
    let token = a4n_config::required_non_empty_env_string("A4N_GALGAME_RECORD_WORKER_TOKEN")?;
    let worker = GalgameRecordWorker {
        database: DbHandle::connect_default(database_url).await?,
        data_dir: Arc::new(a4n_config::app_config::AppConfig::default().data_dir),
        token: Arc::from(token),
    };
    let app = Router::new()
        .route(WORKER_HEALTH_PATH, get(health))
        .route(WORKER_CAPABILITIES_PATH, get(capabilities))
        .route(
            &format!("/v1/commands/{GALGAME_RECORD_OPERATION}"),
            post(command).layer(DefaultBodyLimit::max(COMMAND_BODY_LIMIT_BYTES + 4096)),
        )
        .route(
            &format!(
                "/v1/commands/{}",
                a4n_galgame_host_contract::pipeline::GALGAME_PIPELINE_RUN_OPERATION
            ),
            post(pipeline_stream::run)
                .layer(DefaultBodyLimit::max(COMMAND_BODY_LIMIT_BYTES + 4096)),
        )
        .route(
            &format!("/v1/commands/{GALGAME_ASSET_GENERATE_OPERATION}"),
            post(asset_generation_stream::generate)
                .layer(DefaultBodyLimit::max(COMMAND_BODY_LIMIT_BYTES + 4096)),
        )
        .with_state(worker);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(a4n_worker_runtime::wait_for_shutdown_signal())
        .await?;
    Ok(())
}

async fn health(State(worker): State<GalgameRecordWorker>, headers: HeaderMap) -> Response {
    if !worker.authorized(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let status = match worker.database.ping().await {
        Ok(()) => WorkerHealthStatus::Healthy,
        Err(_) => WorkerHealthStatus::Degraded,
    };
    Json(WorkerHealth {
        schema_version: WORKER_SCHEMA_VERSION,
        worker_id: GALGAME_RECORD_WORKER_ID.into(),
        status,
        version: env!("CARGO_PKG_VERSION").into(),
    })
    .into_response()
}

async fn capabilities(State(worker): State<GalgameRecordWorker>, headers: HeaderMap) -> Response {
    if !worker.authorized(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(WorkerCapabilities {
        schema_version: WORKER_SCHEMA_VERSION,
        worker_id: GALGAME_RECORD_WORKER_ID.into(),
        capabilities: vec![WorkerCapability {
            name: GALGAME_RECORD_CAPABILITY.into(),
            version: GALGAME_RECORD_CONTRACT_VERSION.into(),
            enabled: true,
        }],
    })
    .into_response()
}

async fn command(
    State(worker): State<GalgameRecordWorker>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<GalgameRecordInput>>,
) -> Response {
    a4n_worker_runtime::worker_command_response(
        worker.authorized(&headers),
        request,
        |request| async move {
            request.validate_worker_command(
                GALGAME_RECORD_OPERATION,
                GALGAME_RECORD_WORKER_ID,
                "Galgame record worker",
            )?;
            let user_id = request.principal.require_user_id()?;
            let project_id = request.payload.project_id;
            request.require_project_scope(project_id)?;
            worker
                .execute(user_id, project_id, request.payload.command)
                .await
                .map_err(a4n_worker_db_adapter::map_app_error)
        },
        || StatusCode::UNAUTHORIZED.into_response(),
    )
    .await
}

impl GalgameRecordWorker {
    async fn execute(
        &self,
        user_id: i64,
        project_id: i64,
        command: GalgameRecordCommand,
    ) -> Result<serde_json::Value, AppError> {
        use GalgameRecordCommand::*;
        Ok(match command {
            Script => serde_json::to_value(self.read_script(user_id, project_id).await?)?,
            EnsureRegenerationSafe => {
                self.ensure_regeneration_safe(user_id, project_id).await?;
                serde_json::Value::Null
            }
            PreparePipelinePreview(input) => {
                if project_id != input.project_id {
                    return Err(AppError::InvalidArgument(
                        "预览项目与 Galgame Worker 作用域不同".into(),
                    ));
                }
                serde_json::to_value(self.prepare_pipeline_preview(user_id, input).await?)?
            }
            SaveBranchPlan(input) => {
                serde_json::to_value(self.save_branch_plan(user_id, project_id, input).await?)?
            }
            AdoptBranchPlan(input) => {
                serde_json::to_value(self.adopt_branch_plan(user_id, project_id, input).await?)?
            }
            EditScript(edit) => self.edit_script(user_id, project_id, edit).await?,
            BindMedia(input) => {
                serde_json::to_value(self.bind_media(user_id, project_id, input).await?)?
            }
            UnbindMedia(input) => {
                serde_json::to_value(self.unbind_media(user_id, project_id, input).await?)?
            }
            CheckAudioTarget(line_id) => {
                self.check_audio_target(user_id, project_id, line_id)
                    .await?;
                serde_json::Value::Null
            }
            ImportAudio(input) => {
                serde_json::to_value(self.import_audio(user_id, project_id, input).await?)?
            }
            ReadAssetPlan => {
                serde_json::to_value(self.read_galgame_asset_plan(user_id, project_id).await?)?
            }
            PlanAssets => {
                serde_json::to_value(self.plan_galgame_assets(user_id, project_id).await?)?
            }
            SaveStoryGraph(input) => {
                serde_json::to_value(self.save(user_id, project_id, input).await?)?
            }
            StoryRuntimeState(input) => {
                serde_json::to_value(self.runtime_state(user_id, project_id, input).await?)?
            }
            StartStoryRuntime(input) => {
                serde_json::to_value(self.start_runtime(user_id, project_id, input).await?)?
            }
            AdvanceStoryRuntime(input) => {
                serde_json::to_value(self.advance_runtime(user_id, project_id, input).await?)?
            }
            ExportWebgal => serde_json::to_value(self.export_webgal(user_id, project_id).await?)?,
        })
    }
}
