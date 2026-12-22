//! Manifest-driven stateful Worker RPC adapters.
//!
//! Worker processes already expose one stable JSON contract. Keeping the
//! transport here prevents every capability from compiling another copy of
//! the same HTTP/envelope adapter.

use a4n_agent_runtime_contract::{
    AGENT_APPROVAL_RESOLVE_OPERATION, AGENT_DELEGATION_REVIEW_OPERATION,
    AGENT_DELEGATION_SPAWN_OPERATION, AGENT_EVENT_LIST_OPERATION, AGENT_MEMORY_CREATE_OPERATION,
    AGENT_MEMORY_LIST_OPERATION, AGENT_MEMORY_RETRACT_OPERATION, AGENT_RUN_CONTROL_CHILD_OPERATION,
    AGENT_RUN_CONTROL_OPERATION, AGENT_RUN_SEND_CHILD_OPERATION, AGENT_RUN_SEND_OPERATION,
    AGENT_RUN_SHOW_OPERATION, AGENT_SKILL_LOAD_OPERATION, AGENT_SKILL_SEARCH_OPERATION,
    AGENT_SKILL_SETTINGS_LIST_OPERATION, AGENT_SKILL_SETTINGS_UPDATE_OPERATION,
    AGENT_THREAD_ARCHIVE_OPERATION, AGENT_THREAD_CREATE_OPERATION,
    AGENT_THREAD_ENSURE_MAIN_OPERATION, AGENT_THREAD_FORK_OPERATION, AGENT_THREAD_LIST_OPERATION,
    AGENT_THREAD_MESSAGES_OPERATION, AGENT_THREAD_SHOW_OPERATION, AGENT_THREAD_UPDATE_OPERATION,
    AGENT_TOOL_DESCRIBE_OPERATION, AGENT_TOOL_SEARCH_OPERATION,
};
use a4n_api_contract::project::{
    AssetDependencyGraph, AssetGraphNodeDetail, ProjectAssetGraphApplicationPort,
};
use a4n_artifact_media_contract::{
    ARTIFACT_MEDIA_WORKER_ID,
    video::{
        CreateTrimmedVideoInput, PrepareVideoTrimInput, VIDEO_CREATE_TRIMMED_OPERATION,
        VIDEO_PLAYBACK_OPERATION, VIDEO_PREPARE_TRIM_OPERATION, VIDEO_REFERENCE_IMAGES_OPERATION,
        VIDEO_UPDATE_OPERATION, VideoIdInput, VideoReferenceImagesInput, VideoUpdateInput,
    },
};
use a4n_asset_graph_worker_contract::{ASSET_GRAPH_NODE_DETAIL_OPERATION, ASSET_GRAPH_OPERATION};
use a4n_canvas_record_worker_contract::{
    CANVAS_GRAPH_EDIT_OPERATION, CANVAS_GRAPH_GET_OPERATION, CANVAS_GRAPH_PLAN_OPERATION,
    CANVAS_GRAPH_READ_OPERATION, CANVAS_GRAPH_SAVE_OPERATION, CANVAS_MEDIA_ARTIFACT_OPERATION,
    CANVAS_MEDIA_REGISTER_IMPORT_OPERATION, CANVAS_NODE_PREPARE_OPERATION,
    CANVAS_NODE_RESULT_OPERATION, CANVAS_TEXT_ARTIFACT_OPERATION, CANVAS_TEXT_PREPARE_OPERATION,
    CANVAS_VIDEO_ASSEMBLY_BEGIN_OPERATION, CANVAS_VIDEO_FILE_PUBLISH_OPERATION,
    CANVAS_VIDEO_FRAME_CREATE_OPERATION, CANVAS_VIDEO_FRAME_PREPARE_OPERATION,
    CANVAS_VIDEO_GENERATION_REGISTER_OPERATION, CANVAS_VIDEO_IMPORT_OPERATION,
    CanvasArtifactResult, CanvasGraphPlan, CanvasGraphPlanInput,
    CanvasGraphPreparationApplicationPort, CanvasImportedMediaRegistration,
    CanvasMediaAssetSummary, CanvasNodeWorkerPort,
    media_node::{
        ApplyCanvasMediaArtifactInput, BeginCanvasAssemblyInput, CanvasAssemblyPlan,
        CanvasFramePlan, CanvasMediaRecordApplicationPort, CanvasMediaRegistrationError,
        CreateCanvasFrameInput, CreateImportedCanvasVideoInput, PrepareCanvasFrameInput,
        PrepareCanvasNodeInput, PreparedCanvasNode, PublishCanvasVideoFileInput,
        RegisterCanvasImportedMediaInput, RegisterCanvasVideoGenerationInput,
    },
    result_node::ApplyCanvasResultNodeInput,
    text_node::{ApplyCanvasTextArtifactInput, PrepareCanvasTextNodeInput, PreparedCanvasTextNode},
};
use a4n_error::AppError;
use a4n_import_review_worker_contract::{
    IMPORT_REVIEW_DEDUP_OPERATION, IMPORT_REVIEW_DELETE_OPERATION, IMPORT_REVIEW_DETAIL_OPERATION,
    IMPORT_REVIEW_LIST_INDEX_OPERATION, IMPORT_REVIEW_LIST_OPERATION,
    IMPORT_REVIEW_REJECT_OPERATION, IMPORT_VALIDATE_FAMILY_MANIFEST_OPERATION,
};
use a4n_process_catalog::stateful_worker_catalog_entry_ref;
use a4n_source_snapshot_worker_contract::{
    SOURCE_SNAPSHOT_CHAPTER_INDEX_OPERATION, SOURCE_SNAPSHOT_CHAPTER_OPERATION,
    SOURCE_SNAPSHOT_CHAPTERS_OPERATION,
};
use a4n_video_record_worker_contract::{
    CreateImportedChapterVideoInput, VIDEO_PROMPT_LIST_OPERATION,
    VIDEO_PROMPT_VALIDATE_SOURCE_OPERATION, VIDEO_RECORD_IMPORT_CHAPTER_OPERATION,
    VIDEO_RECORD_LIST_OPERATION, VIDEO_RECORD_SELECT_SEGMENT_OPERATION,
};
use a4n_worker_client::{
    EncodedWorkerCommand, EncodedWorkerResponse, HttpWorkerClient, WorkerClientError,
    WorkerClientErrorPolicy, map_worker_client_error, map_worker_response_error,
    user_principal_with_scope, worker_response_payload,
};
use a4n_worker_contract::{
    WORKER_SCHEMA_VERSION, WorkerEnvelope, WorkerError, WorkerErrorCode, WorkerLease,
    WorkerPrincipal, WorkerResponse,
};
use async_trait::async_trait;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

mod galgame;
mod manga;
mod video;
pub(crate) use galgame::GalgameRpcClient;
pub(crate) use manga::MangaRpcClient;
pub(crate) use video::VideoPromptMutationApplicationAdapter;

#[derive(Clone, Debug)]
enum WorkerTransport {
    Bootstrap(HttpWorkerClient),
    Package(Arc<a4n_runtime::PackageWorkerRegistry>),
}

#[derive(Clone, Debug)]
pub(crate) struct WorkerRpcClient {
    transport: WorkerTransport,
    worker_name: String,
}

impl WorkerRpcClient {
    fn from_registry(worker_name: &str, registry: Arc<a4n_runtime::PackageWorkerRegistry>) -> Self {
        Self {
            transport: WorkerTransport::Package(registry),
            worker_name: worker_name.into(),
        }
    }

    pub(crate) fn from_catalog(worker_name: &str) -> Self {
        let entry = stateful_worker_catalog_entry_ref(worker_name)
            .expect("embedded worker catalog must contain every RPC adapter");
        let url_env = entry
            .url_env
            .as_deref()
            .expect("stateful worker catalog must declare url_env");
        let token_env = url_env
            .strip_suffix("_URL")
            .map(|prefix| format!("{prefix}_TOKEN"))
            .unwrap_or_else(|| format!("{url_env}_TOKEN"));
        let url = std::env::var(url_env)
            .ok()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| {
                std::env::var(&entry.addr_env)
                    .ok()
                    .filter(|value| !value.trim().is_empty())
                    .map(|value| format!("http://{value}"))
            })
            .unwrap_or_else(|| format!("http://{}", entry.default_addr));
        let token = std::env::var(&token_env)
            .ok()
            .filter(|value| !value.trim().is_empty());
        let transport = HttpWorkerClient::new(url, entry.name.clone())
            .with_auth_header(a4n_worker_contract::worker_auth_header(&entry.name));
        let transport = match token {
            Some(token) => transport.with_auth_token(token),
            None => transport,
        };
        Self {
            transport: WorkerTransport::Bootstrap(transport),
            worker_name: entry.name.clone(),
        }
    }

    pub(crate) async fn command<P, O>(
        &self,
        user_id: i64,
        project_id: Option<i64>,
        operation: &str,
        payload: P,
    ) -> Result<O, AppError>
    where
        P: Serialize,
        O: DeserializeOwned,
    {
        let principal =
            user_principal_with_scope(user_id, project_id, "user_id 和 project_id 必须大于 0")?;
        self.command_with_principal(principal, project_id, operation, payload, false)
            .await
    }

    pub(crate) async fn service_command<P, O>(
        &self,
        project_id: Option<i64>,
        operation: &str,
        payload: P,
    ) -> Result<O, AppError>
    where
        P: Serialize,
        O: DeserializeOwned,
    {
        let principal = WorkerPrincipal {
            kind: a4n_worker_contract::WorkerPrincipalKind::Service,
            subject: "runtime".into(),
        };
        self.command_with_principal(principal, project_id, operation, payload, false)
            .await
    }

    async fn service_result<P: Serialize, O: DeserializeOwned>(
        &self,
        operation: &str,
        payload: P,
    ) -> Result<O, AppError> {
        self.command_with_principal(
            WorkerPrincipal {
                kind: a4n_worker_contract::WorkerPrincipalKind::Service,
                subject: "runtime".into(),
            },
            None,
            operation,
            payload,
            true,
        )
        .await
    }

    async fn command_with_principal<P, O>(
        &self,
        principal: WorkerPrincipal,
        project_id: Option<i64>,
        operation: &str,
        payload: P,
        result_only: bool,
    ) -> Result<O, AppError>
    where
        P: Serialize,
        O: DeserializeOwned,
    {
        let (transport, envelope) =
            self.resolve_command(principal, project_id, operation, result_only)?;
        let command = transport
            .encode_command(operation, envelope, payload)
            .map_err(|error| self.command_error(error))?;
        let response: WorkerResponse<O> = self
            .send_command(command)
            .await?
            .decode()
            .map_err(|error| self.command_error(error))?;
        worker_response_payload(response, &self.worker_name, Some(operation), |error| {
            map_worker_response_error_for_worker(error, &self.worker_name, operation)
        })
    }

    fn resolve_command(
        &self,
        principal: WorkerPrincipal,
        project_id: Option<i64>,
        operation: &str,
        result_only: bool,
    ) -> Result<(HttpWorkerClient, WorkerEnvelope<()>), AppError> {
        let request_id = Uuid::new_v4().to_string();
        let request = WorkerEnvelope {
            schema_version: WORKER_SCHEMA_VERSION,
            request_id: request_id.clone(),
            trace_id: request_id,
            principal,
            operation_id: operation.to_string(),
            idempotency_key: Uuid::new_v4().to_string(),
            project_id,
            root_project_id: None,
            target_revision: None,
            runtime_config_snapshot_ref: None,
            lease: WorkerLease::control_request(self.worker_name.clone()),
            payload: (),
        };
        let transport = match &self.transport {
            WorkerTransport::Bootstrap(client) => client.clone(),
            WorkerTransport::Package(registry)
                if result_only && self.worker_name == "agent-worker" =>
            {
                registry.agent_result_client()?
            }
            WorkerTransport::Package(registry) => registry.client(&self.worker_name)?,
        };
        Ok((transport, request))
    }

    async fn send_command(
        &self,
        command: EncodedWorkerCommand<'_>,
    ) -> Result<EncodedWorkerResponse, AppError> {
        command
            .send()
            .await
            .map_err(|error| self.command_error(error))
    }

    fn command_error(&self, error: WorkerClientError) -> AppError {
        let policy = match self.worker_name.as_str() {
            "canvas-record-worker" | "video-record-worker" | ARTIFACT_MEDIA_WORKER_ID => {
                WorkerClientErrorPolicy::TransientAsTimeout
            }
            _ => WorkerClientErrorPolicy::Configuration,
        };
        map_worker_client_error(error, &self.worker_name, policy)
    }
}

fn map_worker_response_error_for_worker(
    error: &WorkerError,
    worker_name: &str,
    operation: &str,
) -> AppError {
    match error.code {
        WorkerErrorCode::InvalidRequest => AppError::InvalidArgument(error.message.clone()),
        WorkerErrorCode::Unauthorized => AppError::Forbidden(error.message.clone()),
        WorkerErrorCode::NotFound => AppError::NotFound(error.message.clone()),
        WorkerErrorCode::Conflict | WorkerErrorCode::VersionMismatch => AppError::InvalidState {
            current: error.message.clone(),
            operation: operation.to_string(),
        },
        WorkerErrorCode::Unavailable | WorkerErrorCode::Timeout if error.retryable => {
            AppError::Timeout(format!("{worker_name} {operation} 失败: {}", error.message))
        }
        WorkerErrorCode::Cancelled => AppError::Cancelled,
        _ => map_worker_response_error(error, worker_name, operation),
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CanvasRpcClient {
    rpc: WorkerRpcClient,
}

impl CanvasRpcClient {
    pub(crate) fn from_registry(registry: Arc<a4n_runtime::PackageWorkerRegistry>) -> Self {
        Self {
            rpc: WorkerRpcClient::from_registry("canvas-record-worker", registry),
        }
    }
}

#[async_trait]
impl CanvasMediaRecordApplicationPort for CanvasRpcClient {
    async fn create_imported_video_record(
        &self,
        user_id: i64,
        input: CreateImportedCanvasVideoInput<'_>,
    ) -> Result<i64, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                CANVAS_VIDEO_IMPORT_OPERATION,
                input,
            )
            .await
    }

    async fn begin_video_assembly(
        &self,
        user_id: i64,
        input: BeginCanvasAssemblyInput,
    ) -> Result<CanvasAssemblyPlan, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                CANVAS_VIDEO_ASSEMBLY_BEGIN_OPERATION,
                input,
            )
            .await
    }

    async fn prepare_video_frame(
        &self,
        user_id: i64,
        input: PrepareCanvasFrameInput,
    ) -> Result<CanvasFramePlan, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                CANVAS_VIDEO_FRAME_PREPARE_OPERATION,
                input,
            )
            .await
    }

    async fn create_video_frame(
        &self,
        user_id: i64,
        input: CreateCanvasFrameInput,
    ) -> Result<i64, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.frame.project_id),
                CANVAS_VIDEO_FRAME_CREATE_OPERATION,
                input,
            )
            .await
    }
}

#[async_trait]
impl a4n_api_contract::canvas::CanvasReadApplicationPort for CanvasRpcClient {
    async fn get_graph(
        &self,
        user_id: i64,
        input: a4n_api_contract::canvas::GetCanvasGraphInput,
    ) -> Result<a4n_api_contract::canvas::CanvasGraphDocument, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                CANVAS_GRAPH_GET_OPERATION,
                input,
            )
            .await
    }

    async fn read_graph(
        &self,
        user_id: i64,
        input: a4n_api_contract::canvas::ReadCanvasGraphInput,
    ) -> Result<a4n_api_contract::canvas::CanvasGraphReadResult, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                CANVAS_GRAPH_READ_OPERATION,
                input,
            )
            .await
    }
}

#[async_trait]
impl a4n_api_contract::canvas::CanvasMutationApplicationPort for CanvasRpcClient {
    async fn save_graph(
        &self,
        user_id: i64,
        input: a4n_api_contract::canvas::SaveCanvasGraphInput,
    ) -> Result<a4n_api_contract::canvas::CanvasGraphSaveResult, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                CANVAS_GRAPH_SAVE_OPERATION,
                input,
            )
            .await
    }

    async fn edit_graph(
        &self,
        user_id: i64,
        input: a4n_api_contract::canvas::EditCanvasGraphInput,
    ) -> Result<a4n_api_contract::canvas::CanvasGraphEditResult, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                CANVAS_GRAPH_EDIT_OPERATION,
                input,
            )
            .await
    }
}

#[async_trait]
impl CanvasGraphPreparationApplicationPort for CanvasRpcClient {
    async fn plan(
        &self,
        user_id: i64,
        input: CanvasGraphPlanInput,
    ) -> Result<CanvasGraphPlan, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id()),
                CANVAS_GRAPH_PLAN_OPERATION,
                input,
            )
            .await
    }
}

#[async_trait]
impl CanvasNodeWorkerPort for CanvasRpcClient {
    async fn prepare_node(
        &self,
        user_id: i64,
        input: PrepareCanvasNodeInput,
    ) -> Result<PreparedCanvasNode, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.target.project_id),
                CANVAS_NODE_PREPARE_OPERATION,
                input,
            )
            .await
    }

    async fn prepare_text_node(
        &self,
        user_id: i64,
        input: PrepareCanvasTextNodeInput,
    ) -> Result<PreparedCanvasTextNode, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.target.project_id),
                CANVAS_TEXT_PREPARE_OPERATION,
                input,
            )
            .await
    }

    async fn apply_text_artifact(
        &self,
        user_id: i64,
        input: ApplyCanvasTextArtifactInput,
    ) -> Result<CanvasArtifactResult, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.target.project_id),
                CANVAS_TEXT_ARTIFACT_OPERATION,
                input,
            )
            .await
    }

    async fn apply_media_artifact(
        &self,
        user_id: i64,
        input: ApplyCanvasMediaArtifactInput,
    ) -> Result<CanvasArtifactResult, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.target.project_id),
                CANVAS_MEDIA_ARTIFACT_OPERATION,
                input,
            )
            .await
    }

    async fn register_video_generation(
        &self,
        user_id: i64,
        input: RegisterCanvasVideoGenerationInput,
    ) -> Result<a4n_domain::media::GeneratedVideoRecord, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.target.project_id),
                CANVAS_VIDEO_GENERATION_REGISTER_OPERATION,
                input,
            )
            .await
    }

    async fn publish_video_file(
        &self,
        user_id: i64,
        input: PublishCanvasVideoFileInput,
    ) -> Result<a4n_domain::media::GeneratedVideoRecord, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.target.project_id),
                CANVAS_VIDEO_FILE_PUBLISH_OPERATION,
                input,
            )
            .await
    }

    async fn apply_result_node(
        &self,
        user_id: i64,
        input: ApplyCanvasResultNodeInput,
    ) -> Result<serde_json::Value, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.target.project_id),
                CANVAS_NODE_RESULT_OPERATION,
                input,
            )
            .await
    }

    async fn register_imported_media(
        &self,
        user_id: i64,
        input: RegisterCanvasImportedMediaInput,
    ) -> Result<CanvasMediaAssetSummary, CanvasMediaRegistrationError> {
        let result: CanvasImportedMediaRegistration = self
            .rpc
            .command(
                user_id,
                Some(input.project_id),
                CANVAS_MEDIA_REGISTER_IMPORT_OPERATION,
                input,
            )
            .await
            .map_err(CanvasMediaRegistrationError::OutcomeUnknown)?;
        result.map_err(|error| {
            CanvasMediaRegistrationError::Rejected(map_worker_response_error_for_worker(
                &error,
                &self.rpc.worker_name,
                CANVAS_MEDIA_REGISTER_IMPORT_OPERATION,
            ))
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ImportReviewRpcClient {
    rpc: WorkerRpcClient,
}

#[derive(Clone, Debug)]
pub(crate) struct VideoRpcClient {
    rpc: WorkerRpcClient,
}

impl VideoRpcClient {
    pub(crate) fn from_registry(registry: Arc<a4n_runtime::PackageWorkerRegistry>) -> Self {
        Self {
            rpc: WorkerRpcClient::from_registry("video-record-worker", registry),
        }
    }
}

#[async_trait]
impl a4n_api_contract::video::VideoChapterRecordApplicationPort for VideoRpcClient {
    async fn select_segment(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
        video_id: i64,
        input: a4n_api_contract::video::SelectSegmentVideoInput,
    ) -> Result<a4n_api_contract::video::GeneratedVideoSummary, AppError> {
        self.rpc
            .command(
                user_id,
                Some(project_id),
                VIDEO_RECORD_SELECT_SEGMENT_OPERATION,
                json!({
                    "project_id": project_id,
                    "chapter_id": chapter_id,
                    "video_id": video_id,
                    "input": input
                }),
            )
            .await
    }
    async fn list_by_chapter(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<Vec<a4n_api_contract::video::GeneratedVideoSummary>, AppError> {
        self.rpc
            .command(
                user_id,
                Some(project_id),
                VIDEO_RECORD_LIST_OPERATION,
                json!({ "project_id": project_id, "chapter_id": chapter_id }),
            )
            .await
    }
}

#[async_trait]
impl a4n_api_contract::video::ChapterVideoImportApplicationPort for VideoRpcClient {
    async fn create_imported_chapter_video_record(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
        prompt_id: i64,
        facts: a4n_video_host_contract::ImportedVideoRecordFacts<'_>,
    ) -> Result<a4n_api_contract::video::VideoImportRecordSummary, AppError> {
        self.rpc
            .command(
                user_id,
                Some(project_id),
                VIDEO_RECORD_IMPORT_CHAPTER_OPERATION,
                CreateImportedChapterVideoInput {
                    project_id,
                    chapter_id,
                    prompt_id,
                    properties: facts.properties,
                    source_file_name: facts.source_file_name.into(),
                    source_extension: facts.source_extension.into(),
                    imported_at: facts.imported_at.into(),
                },
            )
            .await
    }
}

pub(crate) struct VideoMediaRpcClient(WorkerRpcClient);

impl VideoMediaRpcClient {
    pub(crate) fn from_catalog() -> Self {
        Self(WorkerRpcClient::from_catalog(ARTIFACT_MEDIA_WORKER_ID))
    }
}

#[async_trait]
impl a4n_api_contract::video::VideoMediaApplicationPort for VideoMediaRpcClient {
    async fn prepare_trim(
        &self,
        user_id: i64,
        video_id: i64,
        start_secs: f32,
        end_secs: f32,
    ) -> Result<a4n_api_contract::video::VideoTrimPlan, AppError> {
        self.0
            .command(
                user_id,
                None,
                VIDEO_PREPARE_TRIM_OPERATION,
                PrepareVideoTrimInput {
                    video_id,
                    start_secs,
                    end_secs,
                },
            )
            .await
    }

    async fn create_trimmed_record(
        &self,
        user_id: i64,
        plan: a4n_api_contract::video::VideoTrimPlan,
    ) -> Result<a4n_api_contract::video::GeneratedVideoSummary, AppError> {
        self.0
            .command(
                user_id,
                Some(plan.source.project_id),
                VIDEO_CREATE_TRIMMED_OPERATION,
                CreateTrimmedVideoInput {
                    project_id: plan.source.project_id,
                    source_video_id: plan.source.id,
                    start_secs: plan.start_secs,
                    end_secs: plan.end_secs,
                },
            )
            .await
    }

    async fn playback_source(
        &self,
        user_id: i64,
        video_id: i64,
    ) -> Result<a4n_api_contract::video::GeneratedVideoSummary, AppError> {
        self.0
            .command(
                user_id,
                None,
                VIDEO_PLAYBACK_OPERATION,
                VideoIdInput { video_id },
            )
            .await
    }

    async fn update(
        &self,
        user_id: i64,
        video_id: i64,
        input: a4n_api_contract::video::UpdateGeneratedVideoInput,
    ) -> Result<a4n_api_contract::video::GeneratedVideoSummary, AppError> {
        self.0
            .command(
                user_id,
                None,
                VIDEO_UPDATE_OPERATION,
                VideoUpdateInput { video_id, input },
            )
            .await
    }

    async fn validated_reference_images(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: Option<i64>,
        reference_image_ids_json: Option<&serde_json::Value>,
    ) -> Result<Vec<a4n_api_contract::image::GeneratedImageSummary>, AppError> {
        self.0
            .command(
                user_id,
                Some(project_id),
                VIDEO_REFERENCE_IMAGES_OPERATION,
                VideoReferenceImagesInput {
                    project_id,
                    chapter_id,
                    reference_image_ids_json: reference_image_ids_json.cloned(),
                },
            )
            .await
    }
}

#[async_trait]
impl a4n_api_contract::video::VideoPromptReadApplicationPort for VideoRpcClient {
    async fn list_chapter(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_id: i64,
    ) -> Result<Vec<a4n_api_contract::video::ChapterVideoPromptSummary>, AppError> {
        self.rpc
            .command(
                user_id,
                Some(project_id),
                VIDEO_PROMPT_LIST_OPERATION,
                json!({ "project_id": project_id, "chapter_id": chapter_id }),
            )
            .await
    }

    async fn validate_project_chapter_source(
        &self,
        project_id: i64,
        chapter_id: i64,
        operation: &str,
        writable: bool,
    ) -> Result<(), AppError> {
        self.rpc
            .service_command(
                Some(project_id),
                VIDEO_PROMPT_VALIDATE_SOURCE_OPERATION,
                json!({
                    "project_id": project_id,
                    "chapter_id": chapter_id,
                    "operation": operation,
                    "writable": writable
                }),
            )
            .await
    }
}

#[derive(Clone, Debug)]
pub(crate) struct AgentRpcClient {
    rpc: WorkerRpcClient,
}

impl AgentRpcClient {
    pub(crate) fn from_registry(registry: Arc<a4n_runtime::PackageWorkerRegistry>) -> Self {
        Self {
            rpc: WorkerRpcClient::from_registry("agent-worker", registry),
        }
    }
}

#[async_trait]
impl a4n_agent_runtime_contract::AgentHostApplicationPort for AgentRpcClient {
    async fn request(
        &self,
        input: a4n_agent_runtime_contract::AgentHostRequest,
    ) -> Result<serde_json::Value, AppError> {
        let operation = a4n_agent_runtime_contract::AGENT_HOST_STATE_OPERATION;
        if input.finishes_work() {
            self.rpc.service_result(operation, input).await
        } else {
            self.rpc.service_command(None, operation, input).await
        }
    }
}

#[async_trait]
impl a4n_api_contract::agent::AgentResourceAccessApplicationPort for AgentRpcClient {
    async fn verify_chapters_in_project(
        &self,
        user_id: i64,
        project_id: i64,
        chapter_ids: &[i64],
        source_chapter_ids: &[i64],
    ) -> Result<(), AppError> {
        use a4n_agent_runtime_contract::{
            AgentHostApplicationPort, AgentHostRequest, AgentWorkerChapterScopeRequest,
        };
        self.request(AgentHostRequest::VerifyChapters(
            AgentWorkerChapterScopeRequest {
                user_id,
                project_id,
                chapter_ids: chapter_ids.to_vec(),
                source_chapter_ids: source_chapter_ids.to_vec(),
            },
        ))
        .await
        .map(|_| ())
    }
}

#[async_trait]
impl a4n_agent_runtime_contract::AgentGenerationCancelApplicationPort for AgentRpcClient {
    async fn generation_cancel_candidate(
        &self,
        task_id: &str,
        attempt: u32,
    ) -> Result<Option<a4n_agent_runtime_contract::AgentGenerationCancelSnapshot>, AppError> {
        self.rpc
            .service_result(
                a4n_agent_runtime_contract::AGENT_GENERATION_CANCEL_READ_OPERATION,
                a4n_api_contract::generation_tasks::CancelGenerationTaskInput {
                    task_id: task_id.into(),
                    attempt,
                },
            )
            .await
    }
}

#[async_trait]
impl a4n_agent_runtime_contract::AgentWorkflowCancelApplicationPort for AgentRpcClient {
    async fn workflow_cancel_candidate(
        &self,
        workflow_run_id: i64,
    ) -> Result<Option<a4n_agent_runtime_contract::AgentWorkflowCancelSnapshot>, AppError> {
        self.rpc
            .service_result(
                a4n_agent_runtime_contract::AGENT_WORKFLOW_CANCEL_READ_OPERATION,
                workflow_run_id,
            )
            .await
    }
}

#[async_trait]
impl a4n_agent_runtime_contract::AgentExternalTaskWaitApplicationPort for AgentRpcClient {
    async fn external_task_wait(
        &self,
        run_id: i64,
        execution_id: i64,
    ) -> Result<Option<a4n_agent_runtime_contract::AgentExternalTaskWaitSnapshot>, AppError> {
        self.rpc
            .service_result(
                a4n_agent_runtime_contract::AGENT_EXTERNAL_TASK_WAIT_READ_OPERATION,
                a4n_agent_runtime_contract::AgentExternalTaskWaitReadInput {
                    run_id,
                    execution_id,
                },
            )
            .await
    }
}

#[async_trait]
impl a4n_agent_runtime_contract::AgentGenerationBindingApplicationPort for AgentRpcClient {
    async fn bind_owned_generation(
        &self,
        input: a4n_agent_runtime_contract::AgentGenerationBindInput,
    ) -> Result<(), AppError> {
        self.rpc
            .service_command(
                None,
                a4n_agent_runtime_contract::AGENT_GENERATION_BIND_OPERATION,
                input,
            )
            .await
    }
}

#[async_trait]
impl a4n_agent_runtime_contract::AgentWorkflowBindingApplicationPort for AgentRpcClient {
    async fn bind_owned_workflow(
        &self,
        origin: &a4n_domain::agent::AgentWorkflowOrigin,
        workflow_id: i64,
    ) -> Result<(), AppError> {
        self.rpc
            .service_command(
                None,
                a4n_agent_runtime_contract::AGENT_WORKFLOW_BIND_OPERATION,
                a4n_agent_runtime_contract::AgentWorkflowBindInput {
                    workflow_run_id: workflow_id,
                    origin: origin.clone(),
                },
            )
            .await
    }
}

#[async_trait]
impl a4n_agent_runtime_contract::AgentTaskAccountingPort for AgentRpcClient {
    async fn record_node(
        &self,
        input: a4n_agent_runtime_contract::AgentWorkflowNodeInput,
    ) -> Result<(), AppError> {
        if input.status != "running" {
            return self
                .rpc
                .service_result(
                    a4n_agent_runtime_contract::AGENT_WORKFLOW_NODE_OPERATION,
                    input,
                )
                .await;
        }
        self.rpc
            .service_command(
                None,
                a4n_agent_runtime_contract::AGENT_WORKFLOW_NODE_OPERATION,
                input,
            )
            .await
    }

    async fn prepare_model(
        &self,
        input: a4n_agent_runtime_contract::AgentModelInput,
    ) -> Result<a4n_agent_runtime_contract::AgentModelPreparation, AppError> {
        self.rpc
            .service_command(
                None,
                a4n_agent_runtime_contract::AGENT_MODEL_PREPARE_OPERATION,
                input,
            )
            .await
    }

    async fn record_model(
        &self,
        input: a4n_agent_runtime_contract::AgentModelReceipt,
    ) -> Result<(), AppError> {
        if input.response.is_some() || input.error.is_some() {
            return self
                .rpc
                .service_result(
                    a4n_agent_runtime_contract::AGENT_MODEL_RECORD_OPERATION,
                    input,
                )
                .await;
        }
        self.rpc
            .service_command(
                None,
                a4n_agent_runtime_contract::AGENT_MODEL_RECORD_OPERATION,
                input,
            )
            .await
    }
}

#[async_trait]
impl a4n_api_contract::agent::AgentThreadMutationApplicationPort for AgentRpcClient {
    async fn ensure_main_thread(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::EnsureMainAgentThreadInput,
    ) -> Result<a4n_api_contract::agent::AgentThreadView, AppError> {
        self.rpc
            .command(user_id, None, AGENT_THREAD_ENSURE_MAIN_OPERATION, input)
            .await
    }

    async fn create_thread(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::CreateAgentThreadInput,
    ) -> Result<a4n_api_contract::agent::AgentThreadView, AppError> {
        self.rpc
            .command(user_id, None, AGENT_THREAD_CREATE_OPERATION, input)
            .await
    }

    async fn fork_thread(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::ForkAgentThreadInput,
    ) -> Result<a4n_api_contract::agent::AgentThreadView, AppError> {
        self.rpc
            .command(user_id, None, AGENT_THREAD_FORK_OPERATION, input)
            .await
    }

    async fn update_thread(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::UpdateAgentThreadInput,
    ) -> Result<a4n_api_contract::agent::AgentThreadView, AppError> {
        self.rpc
            .command(user_id, None, AGENT_THREAD_UPDATE_OPERATION, input)
            .await
    }

    async fn archive_thread(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::ArchiveAgentThreadInput,
    ) -> Result<a4n_api_contract::agent::AgentThreadView, AppError> {
        self.rpc
            .command(user_id, None, AGENT_THREAD_ARCHIVE_OPERATION, input)
            .await
    }
}

#[async_trait]
impl a4n_api_contract::agent::AgentThreadReadApplicationPort for AgentRpcClient {
    async fn list_threads(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::ListAgentThreadsInput,
    ) -> Result<Vec<a4n_api_contract::agent::AgentThreadView>, AppError> {
        self.rpc
            .command(user_id, None, AGENT_THREAD_LIST_OPERATION, input)
            .await
    }

    async fn show_thread(
        &self,
        user_id: i64,
        thread_id: &str,
    ) -> Result<a4n_api_contract::agent::AgentThreadSnapshot, AppError> {
        self.rpc
            .command(
                user_id,
                None,
                AGENT_THREAD_SHOW_OPERATION,
                json!(thread_id.to_string()),
            )
            .await
    }

    async fn list_messages(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::ListAgentMessagesInput,
    ) -> Result<Vec<a4n_api_contract::agent::AgentMessageView>, AppError> {
        self.rpc
            .command(user_id, None, AGENT_THREAD_MESSAGES_OPERATION, input)
            .await
    }
}

#[async_trait]
impl a4n_api_contract::agent::AgentRunReadApplicationPort for AgentRpcClient {
    async fn show_run(
        &self,
        user_id: i64,
        run_id: &str,
    ) -> Result<a4n_api_contract::agent::AgentRunView, AppError> {
        self.rpc
            .command(
                user_id,
                None,
                AGENT_RUN_SHOW_OPERATION,
                json!(run_id.to_string()),
            )
            .await
    }
}

#[async_trait]
impl a4n_api_contract::agent::AgentRunMutationApplicationPort for AgentRpcClient {
    async fn send_message(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::SendAgentMessageInput,
        runtime_snapshot_required: bool,
        require_runtime_snapshot_for_new_run: bool,
    ) -> Result<a4n_api_contract::agent::AgentMessageAccepted, AppError> {
        self.rpc
            .command(
                user_id,
                None,
                AGENT_RUN_SEND_OPERATION,
                json!({
                    "input": input,
                    "runtime_snapshot_required": runtime_snapshot_required,
                    "require_runtime_snapshot_for_new_run": require_runtime_snapshot_for_new_run
                }),
            )
            .await
    }

    async fn control_run(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::ControlAgentRunInput,
    ) -> Result<a4n_api_contract::agent::AgentRunView, AppError> {
        self.rpc
            .command(user_id, None, AGENT_RUN_CONTROL_OPERATION, input)
            .await
    }

    async fn send_message_to_child(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::SendAgentMessageToChildInput,
        runtime_snapshot_required: bool,
        require_runtime_snapshot_for_new_run: bool,
    ) -> Result<a4n_api_contract::agent::AgentMessageAccepted, AppError> {
        self.rpc
            .command(
                user_id,
                None,
                AGENT_RUN_SEND_CHILD_OPERATION,
                json!({
                    "input": input,
                    "runtime_snapshot_required": runtime_snapshot_required,
                    "require_runtime_snapshot_for_new_run": require_runtime_snapshot_for_new_run
                }),
            )
            .await
    }

    async fn control_child_agent(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::ControlChildAgentInput,
    ) -> Result<a4n_api_contract::agent::AgentRunView, AppError> {
        self.rpc
            .command(user_id, None, AGENT_RUN_CONTROL_CHILD_OPERATION, input)
            .await
    }
}

#[async_trait]
impl a4n_api_contract::agent::AgentMemoryReadApplicationPort for AgentRpcClient {
    async fn list_memories(
        &self,
        user_id: i64,
        scope_kind: Option<a4n_api_contract::agent::AgentMemoryScopeKind>,
        scope_id: Option<String>,
    ) -> Result<Vec<a4n_api_contract::agent::AgentMemoryView>, AppError> {
        self.rpc
            .command(
                user_id,
                None,
                AGENT_MEMORY_LIST_OPERATION,
                json!({ "scope_kind": scope_kind, "scope_id": scope_id }),
            )
            .await
    }
}

#[async_trait]
impl a4n_api_contract::agent::AgentMemoryMutationApplicationPort for AgentRpcClient {
    async fn create_memory(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::AgentMemoryInput,
    ) -> Result<a4n_api_contract::agent::AgentMemoryView, AppError> {
        self.rpc
            .command(user_id, None, AGENT_MEMORY_CREATE_OPERATION, input)
            .await
    }

    async fn retract_memory(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::RetractAgentMemoryInput,
    ) -> Result<a4n_api_contract::agent::AgentMemoryView, AppError> {
        self.rpc
            .command(user_id, None, AGENT_MEMORY_RETRACT_OPERATION, input)
            .await
    }
}

#[async_trait]
impl a4n_api_contract::agent::AgentEventReadApplicationPort for AgentRpcClient {
    async fn events(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::AgentEventsInput,
    ) -> Result<Vec<a4n_api_contract::agent::AgentEvent>, AppError> {
        self.rpc
            .command(user_id, None, AGENT_EVENT_LIST_OPERATION, input)
            .await
    }
}

#[async_trait]
impl a4n_api_contract::agent::AgentApprovalApplicationPort for AgentRpcClient {
    async fn resolve_approval(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::ResolveAgentApprovalInput,
    ) -> Result<a4n_api_contract::agent::AgentApprovalView, AppError> {
        self.rpc
            .command(user_id, None, AGENT_APPROVAL_RESOLVE_OPERATION, input)
            .await
    }
}

#[async_trait]
impl a4n_api_contract::agent::AgentDelegationApplicationPort for AgentRpcClient {
    async fn spawn_agent(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::SpawnAgentInput,
    ) -> Result<a4n_api_contract::agent::AgentDelegationView, AppError> {
        self.rpc
            .command(user_id, None, AGENT_DELEGATION_SPAWN_OPERATION, input)
            .await
    }

    async fn review_delegation(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::ReviewAgentDelegationInput,
        parent_run_id: Option<i64>,
    ) -> Result<a4n_api_contract::agent::AgentDelegationView, AppError> {
        self.rpc
            .command(
                user_id,
                None,
                AGENT_DELEGATION_REVIEW_OPERATION,
                json!({ "input": input, "parent_run_id": parent_run_id }),
            )
            .await
    }
}

#[async_trait]
impl a4n_api_contract::agent::AgentSkillApplicationPort for AgentRpcClient {
    async fn list_skill_settings(
        &self,
        user_id: i64,
    ) -> Result<a4n_api_contract::agent::AgentSkillSettingsView, AppError> {
        self.rpc
            .command(
                user_id,
                None,
                AGENT_SKILL_SETTINGS_LIST_OPERATION,
                json!(null),
            )
            .await
    }

    async fn update_skill_configuration(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::UpdateAgentSkillConfigurationInput,
    ) -> Result<a4n_api_contract::agent::AgentSkillProfileView, AppError> {
        self.rpc
            .command(user_id, None, AGENT_SKILL_SETTINGS_UPDATE_OPERATION, input)
            .await
    }

    async fn search_skills(
        &self,
        user_id: i64,
        capability: &str,
        input: a4n_api_contract::agent::SearchAgentSkillsInput,
    ) -> Result<a4n_api_contract::agent::AgentSkillSearchResult, AppError> {
        self.rpc
            .command(
                user_id,
                None,
                AGENT_SKILL_SEARCH_OPERATION,
                json!({ "capability": capability, "input": input }),
            )
            .await
    }

    async fn load_skill(
        &self,
        user_id: i64,
        capability: &str,
        input: a4n_api_contract::agent::LoadAgentSkillInput,
    ) -> Result<a4n_api_contract::agent::AgentSkillContent, AppError> {
        self.rpc
            .command(
                user_id,
                None,
                AGENT_SKILL_LOAD_OPERATION,
                json!({ "capability": capability, "input": input }),
            )
            .await
    }
}

#[async_trait]
impl a4n_api_contract::agent::AgentToolReadApplicationPort for AgentRpcClient {
    async fn search_tools(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::SearchAgentToolsInput,
    ) -> Result<a4n_api_contract::agent::AgentToolSearchResult, AppError> {
        self.rpc
            .command(user_id, None, AGENT_TOOL_SEARCH_OPERATION, input)
            .await
    }

    async fn describe_tool(
        &self,
        user_id: i64,
        input: a4n_api_contract::agent::DescribeAgentToolInput,
    ) -> Result<a4n_api_contract::agent::AgentToolDescriptor, AppError> {
        self.rpc
            .command(user_id, None, AGENT_TOOL_DESCRIBE_OPERATION, input)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::WorkerRpcClient;

    #[test]
    fn rpc_clients_take_identity_and_connection_defaults_from_catalog() {
        for worker_name in [
            "agent-worker",
            "asset-graph-worker",
            "canvas-record-worker",
            "import-review-read-worker",
            "manga-record-worker",
            "video-record-worker",
        ] {
            let client = WorkerRpcClient::from_catalog(worker_name);
            assert_eq!(client.worker_name, worker_name);
            assert!(!format!("{client:?}").contains("TOKEN"));
        }
    }
}

impl ImportReviewRpcClient {
    pub(crate) fn from_registry(registry: Arc<a4n_runtime::PackageWorkerRegistry>) -> Self {
        Self {
            rpc: WorkerRpcClient::from_registry("import-review-read-worker", registry),
        }
    }
}

#[async_trait]
impl a4n_api_contract::import_review::ImportReviewReadApplicationPort for ImportReviewRpcClient {
    async fn validate_family_manifest(
        &self,
        user_id: i64,
        package: &a4n_api_contract::project_transfer::ProjectFamilyPackage,
    ) -> Result<(), AppError> {
        self.rpc
            .command(
                user_id,
                None,
                IMPORT_VALIDATE_FAMILY_MANIFEST_OPERATION,
                package,
            )
            .await
    }

    async fn list(
        &self,
        user_id: i64,
        input: a4n_api_contract::import_review::ImportProjectReviewsInput,
    ) -> Result<Vec<a4n_api_contract::import_review::ImportReviewSummary>, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                IMPORT_REVIEW_LIST_OPERATION,
                input,
            )
            .await
    }

    async fn list_index(
        &self,
        user_id: i64,
        input: a4n_api_contract::import_review::ImportProjectReviewsInput,
    ) -> Result<Vec<a4n_api_contract::import_review::ImportReviewListItem>, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                IMPORT_REVIEW_LIST_INDEX_OPERATION,
                input,
            )
            .await
    }

    async fn detail(
        &self,
        user_id: i64,
        input: a4n_api_contract::import_review::ImportReviewIdInput,
    ) -> Result<a4n_api_contract::import_review::ImportReviewSummary, AppError> {
        self.rpc
            .command(user_id, None, IMPORT_REVIEW_DETAIL_OPERATION, input)
            .await
    }

    async fn dedup(
        &self,
        user_id: i64,
        input: a4n_api_contract::import_review::CheckImportDedupInput,
    ) -> Result<a4n_api_contract::import_review::DedupResult, AppError> {
        self.rpc
            .command(
                user_id,
                Some(input.project_id),
                IMPORT_REVIEW_DEDUP_OPERATION,
                input,
            )
            .await
    }
}

#[async_trait]
impl a4n_api_contract::import_review::ImportReviewMutationApplicationPort
    for ImportReviewRpcClient
{
    async fn delete(
        &self,
        user_id: i64,
        input: a4n_api_contract::import_review::ImportReviewIdInput,
    ) -> Result<(), AppError> {
        self.rpc
            .command(user_id, None, IMPORT_REVIEW_DELETE_OPERATION, input)
            .await
    }

    async fn reject(
        &self,
        user_id: i64,
        input: a4n_api_contract::import_review::ImportReviewIdInput,
    ) -> Result<a4n_api_contract::import_review::ImportReviewSummary, AppError> {
        self.rpc
            .command(user_id, None, IMPORT_REVIEW_REJECT_OPERATION, input)
            .await
    }
}

#[derive(Clone, Debug)]
pub(crate) struct AssetGraphRpcClient {
    rpc: WorkerRpcClient,
}

#[derive(Clone, Debug)]
pub(crate) struct SourceSnapshotRpcClient {
    rpc: WorkerRpcClient,
}

impl SourceSnapshotRpcClient {
    pub(crate) fn from_registry(registry: Arc<a4n_runtime::PackageWorkerRegistry>) -> Self {
        Self {
            rpc: WorkerRpcClient::from_registry("source-snapshot-worker", registry),
        }
    }
}

#[async_trait]
impl a4n_api_contract::project::ProjectSourceSnapshotReadApplicationPort
    for SourceSnapshotRpcClient
{
    async fn chapters(
        &self,
        user_id: i64,
        project_id: i64,
    ) -> Result<Vec<a4n_api_contract::project::SourceSnapshotChapterSummary>, AppError> {
        self.rpc
            .command(
                user_id,
                Some(project_id),
                SOURCE_SNAPSHOT_CHAPTERS_OPERATION,
                json!({ "project_id": project_id }),
            )
            .await
    }

    async fn chapter_index(
        &self,
        user_id: i64,
        project_id: i64,
    ) -> Result<Vec<a4n_api_contract::project::SourceSnapshotChapterIndex>, AppError> {
        self.rpc
            .command(
                user_id,
                Some(project_id),
                SOURCE_SNAPSHOT_CHAPTER_INDEX_OPERATION,
                json!({ "project_id": project_id }),
            )
            .await
    }

    async fn chapter(
        &self,
        user_id: i64,
        project_id: i64,
        snapshot_id: Option<i64>,
        source_chapter_id: i64,
    ) -> Result<a4n_api_contract::project::SourceSnapshotChapterSummary, AppError> {
        self.rpc
            .command(
                user_id,
                Some(project_id),
                SOURCE_SNAPSHOT_CHAPTER_OPERATION,
                json!({
                    "project_id": project_id,
                    "snapshot_id": snapshot_id,
                    "source_chapter_id": source_chapter_id
                }),
            )
            .await
    }
}

impl AssetGraphRpcClient {
    pub(crate) fn from_catalog() -> Self {
        Self {
            rpc: WorkerRpcClient::from_catalog("asset-graph-worker"),
        }
    }
}

#[async_trait]
impl ProjectAssetGraphApplicationPort for AssetGraphRpcClient {
    async fn graph(&self, user_id: i64, project_id: i64) -> Result<AssetDependencyGraph, AppError> {
        self.rpc
            .command(
                user_id,
                Some(project_id),
                ASSET_GRAPH_OPERATION,
                json!({ "project_id": project_id }),
            )
            .await
    }

    async fn node_detail(
        &self,
        user_id: i64,
        project_id: i64,
        node_id: String,
    ) -> Result<AssetGraphNodeDetail, AppError> {
        self.rpc
            .command(
                user_id,
                Some(project_id),
                ASSET_GRAPH_NODE_DETAIL_OPERATION,
                json!({ "project_id": project_id, "node_id": node_id }),
            )
            .await
    }
}
