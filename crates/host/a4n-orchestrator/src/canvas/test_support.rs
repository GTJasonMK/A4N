use std::sync::Arc;

use a4n_api_contract::canvas::{CanvasMediaAssetSummary, CanvasRunSummary};
use a4n_canvas_contract::{
    CanvasArtifactResult, CanvasGraphNodeExecutionInput, CanvasGraphNodeExecutionKind,
    CanvasNodeRun, CanvasNodeTarget, CanvasNodeWorkerPort, CanvasResultNodeApplicationPort,
    media_node::{
        ApplyCanvasMediaArtifactInput, CanvasMediaRegistrationError, PrepareCanvasNodeInput,
        PreparedCanvasNode, PublishCanvasVideoFileInput, RegisterCanvasImportedMediaInput,
        RegisterCanvasVideoGenerationInput,
    },
    result_node::ApplyCanvasResultNodeInput,
    text_node::{ApplyCanvasTextArtifactInput, PrepareCanvasTextNodeInput, PreparedCanvasTextNode},
};
use a4n_canvas_record_worker::CanvasRecordWorker;
use a4n_db::DatabaseConnection;
use a4n_error::AppError;
use async_trait::async_trait;

use crate::OrchestratorContext;

pub(super) struct TestCanvasWorker(pub(super) CanvasRecordWorker);

#[async_trait]
impl CanvasNodeWorkerPort for TestCanvasWorker {
    async fn prepare_node(
        &self,
        user_id: i64,
        input: PrepareCanvasNodeInput,
    ) -> Result<PreparedCanvasNode, AppError> {
        self.0
            .prepare_node(user_id, input)
            .await
            .map_err(|error| AppError::ConfigError(error.message().into()))
    }

    async fn prepare_text_node(
        &self,
        user_id: i64,
        input: PrepareCanvasTextNodeInput,
    ) -> Result<PreparedCanvasTextNode, AppError> {
        self.0
            .prepare_text_node(user_id, input)
            .await
            .map_err(|error| AppError::ConfigError(error.message().into()))
    }

    async fn apply_text_artifact(
        &self,
        user_id: i64,
        input: ApplyCanvasTextArtifactInput,
    ) -> Result<CanvasArtifactResult, AppError> {
        self.0
            .apply_text_artifact(user_id, input)
            .await
            .map_err(|error| AppError::ConfigError(error.message().into()))
    }

    async fn apply_media_artifact(
        &self,
        user_id: i64,
        input: ApplyCanvasMediaArtifactInput,
    ) -> Result<CanvasArtifactResult, AppError> {
        self.0
            .apply_media_artifact(user_id, input)
            .await
            .map_err(|error| AppError::ConfigError(error.message().into()))
    }

    async fn register_video_generation(
        &self,
        user_id: i64,
        input: RegisterCanvasVideoGenerationInput,
    ) -> Result<a4n_domain::media::GeneratedVideoRecord, AppError> {
        self.0
            .register_video_generation(user_id, input)
            .await
            .map_err(|error| AppError::ConfigError(error.message().into()))
    }

    async fn publish_video_file(
        &self,
        user_id: i64,
        input: PublishCanvasVideoFileInput,
    ) -> Result<a4n_domain::media::GeneratedVideoRecord, AppError> {
        self.0
            .publish_video_file(user_id, input)
            .await
            .map_err(|error| AppError::ConfigError(error.message().into()))
    }

    async fn apply_result_node(
        &self,
        user_id: i64,
        input: ApplyCanvasResultNodeInput,
    ) -> Result<serde_json::Value, AppError> {
        self.0
            .apply_result_node(user_id, input)
            .await
            .map_err(|error| AppError::ConfigError(error.message().into()))
    }

    async fn register_imported_media(
        &self,
        user_id: i64,
        input: RegisterCanvasImportedMediaInput,
    ) -> Result<CanvasMediaAssetSummary, CanvasMediaRegistrationError> {
        self.0
            .register_imported_media(user_id, input)
            .await
            .map_err(|error| {
                CanvasMediaRegistrationError::OutcomeUnknown(AppError::ConfigError(
                    error.message().into(),
                ))
            })?
            .map_err(|error| {
                CanvasMediaRegistrationError::Rejected(AppError::ConfigError(error.message))
            })
    }
}

pub(super) fn canvas_worker(database: &Arc<DatabaseConnection>) -> TestCanvasWorker {
    TestCanvasWorker(CanvasRecordWorker::new_with_handle(
        a4n_db::DbHandle::new(Arc::clone(database)),
        std::path::PathBuf::from("canvas-database-fixture"),
        "canvas-record-worker",
        "fixture-token",
    ))
}

pub(super) async fn run_result_node(
    context: &OrchestratorContext,
    database: &Arc<DatabaseConnection>,
    target: CanvasNodeTarget,
    graph_version: i32,
    node_kind: &str,
    missing_source_image_node: Option<i64>,
) -> Result<CanvasRunSummary, AppError> {
    let kind = CanvasGraphNodeExecutionKind::from_node_kind(node_kind)
        .map_err(AppError::InvalidArgument)?;
    let step_key = a4n_domain::canvas::canvas_node_step_key(target.node_id)
        .map_err(AppError::InvalidArgument)?;
    let mode = "single_node";
    let mut fingerprint = serde_json::to_value(target)?;
    fingerprint["graph_version"] = graph_version.into();
    let run = context
        .begin_canvas_node_step_workflow_validated(
            target.project_id,
            target.graph_id,
            mode,
            &step_key,
            fingerprint,
        )
        .await?;
    if let Some(source_node_id) = missing_source_image_node {
        context
            .record_canvas_node_checkpoint(
                run.id,
                a4n_domain::canvas::canvas_node_step_key(source_node_id).unwrap(),
                "completed",
                serde_json::json!({}),
                Some(serde_json::json!({"generated_image_id": i64::MAX})),
                None,
                true,
            )
            .await?;
    }
    context
        .run_result_node(
            CanvasGraphNodeExecutionInput {
                kind,
                user_id: 1,
                project_id: target.project_id,
                graph_id: target.graph_id,
                graph_version,
                node_id: target.node_id,
                shared_run: CanvasNodeRun {
                    workflow_run_id: run.id,
                    finalize_on_success: true,
                    graph_version,
                },
                mode: mode.to_string(),
            },
            &canvas_worker(database),
        )
        .await
}
