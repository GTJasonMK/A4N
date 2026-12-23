//! Canvas 领域私有 owner。
//!
//! 保存 Canvas 工作流状态并协调 Video Studio 归档。

use a4n_api_contract::package::PackageId;
use a4n_canvas_contract::{
    CanvasGraphExecutionApplicationPort, CanvasGraphExecutionHostPort,
    CanvasGraphFailureApplicationPort, CanvasGraphPlan, CanvasNodeTarget, CanvasNodeWorkerPort,
    CanvasPreviewNodeApplicationInput, CanvasWorkflowPlan, GenerateCanvasImageInput,
    GenerateCanvasVideoInput, PreparedCanvasGraphRun,
    media_node::{CanvasNodePreparation, PrepareCanvasNodeInput, PreparedCanvasNodeInput},
};
use a4n_db::DbHandle;
use a4n_db::canvas::{VideoStudioProjectExportRows, VideoStudioProjectImportMediaFileWriter};
#[cfg(test)]
use a4n_domain::canvas::{CanvasTextAssetRecord, CanvasTextAssetRecordInput};
use a4n_error::AppError;
use chrono::NaiveDateTime;
use std::collections::BTreeSet;

use super::OrchestratorContext;
use crate::canvas::{
    CanvasNodeRequestPreview, CanvasPreviewApplicationPort, canvas_db_error,
    video_studio_project_import_error,
};
use crate::project::VideoStudioProjectPackage;

impl OrchestratorContext {
    pub(crate) async fn canvas_agent(
        &self,
        workflow_run_id: i64,
    ) -> Result<Option<&dyn a4n_agent_runtime_contract::AgentTaskAccountingPort>, AppError> {
        match self
            .workflow
            .initiator_package_id(workflow_run_id)
            .await?
            .as_deref()
        {
            None => Ok(None),
            Some("agent") => Ok(Some(self.agent_task_accounting.as_ref())),
            Some(package) => Err(AppError::InvalidArgument(format!(
                "Canvas 尚不支持来自功能包 {package} 的调用"
            ))),
        }
    }
}

#[cfg(test)]
use a4n_db::canvas::{CanvasGraphRecordDocument, CanvasGraphRecordInput};

/// Canvas 领域 application owner。
#[derive(Clone)]
pub(super) struct CanvasApplication {
    database: DbHandle,
}

impl CanvasApplication {
    pub(super) fn new(database: DbHandle) -> Self {
        Self { database }
    }

    fn connection(&self) -> &impl a4n_db::DbExecutor {
        self.database.executor()
    }

    #[cfg(test)]
    async fn get_or_create_canvas_graph_record(
        &self,
        project_id: i64,
        graph_id: Option<i64>,
        now: NaiveDateTime,
    ) -> Result<CanvasGraphRecordDocument, AppError> {
        a4n_db::canvas::get_or_create_canvas_graph_record(
            self.connection(),
            project_id,
            graph_id,
            now,
        )
        .await
        .map_err(canvas_db_error)
    }

    #[cfg(test)]
    async fn save_canvas_graph_record(
        &self,
        project_id: i64,
        input: CanvasGraphRecordInput,
        now: NaiveDateTime,
    ) -> Result<CanvasGraphRecordDocument, AppError> {
        a4n_db::canvas::save_canvas_graph_record(self.connection(), project_id, input, now)
            .await
            .map(|saved| saved.document)
            .map_err(canvas_db_error)
    }

    #[cfg(test)]
    async fn upsert_canvas_text_asset_record(
        &self,
        project_id: i64,
        input: CanvasTextAssetRecordInput,
        now: NaiveDateTime,
    ) -> Result<CanvasTextAssetRecord, AppError> {
        a4n_db::canvas::upsert_canvas_text_asset_record(self.connection(), project_id, input, now)
            .await
            .map_err(canvas_db_error)
    }

    async fn mark_canvas_generation_spec_status_record(
        &self,
        generation_spec_id: i64,
        status: &str,
    ) -> Result<(), AppError> {
        a4n_db::canvas::mark_canvas_generation_spec_status_record(
            self.connection(),
            generation_spec_id,
            status,
        )
        .await
        .map_err(canvas_db_error)
    }

    pub(super) async fn video_studio_project_export_rows(
        &self,
        project_id: i64,
    ) -> Result<VideoStudioProjectExportRows, AppError> {
        a4n_db::canvas::video_studio_project_export_rows(self.connection(), project_id)
            .await
            .map_err(canvas_db_error)
    }

    /// 落库已校验的视频画布包（媒体文件写入由 Host writer 完成）。
    pub(super) async fn import_video_studio_package(
        &self,
        user_id: i64,
        package: VideoStudioProjectPackage,
        now: NaiveDateTime,
        media_file_writer: &mut dyn VideoStudioProjectImportMediaFileWriter,
    ) -> Result<i64, AppError> {
        let rows = package.into_import_rows();
        a4n_db::canvas::import_video_studio_project_record(
            self.database.connection(),
            user_id,
            rows,
            now,
            media_file_writer,
        )
        .await
        .map_err(video_studio_project_import_error)
    }
}

impl OrchestratorContext {
    #[cfg(test)]
    pub(crate) async fn get_or_create_canvas_graph_record(
        &self,
        project_id: i64,
        graph_id: Option<i64>,
        now: NaiveDateTime,
    ) -> Result<CanvasGraphRecordDocument, AppError> {
        self.canvas
            .get_or_create_canvas_graph_record(project_id, graph_id, now)
            .await
    }

    #[cfg(test)]
    pub(crate) async fn save_canvas_graph_record(
        &self,
        project_id: i64,
        input: CanvasGraphRecordInput,
        now: NaiveDateTime,
    ) -> Result<CanvasGraphRecordDocument, AppError> {
        self.canvas
            .save_canvas_graph_record(project_id, input, now)
            .await
    }

    #[cfg(test)]
    pub(crate) async fn upsert_canvas_text_asset_record(
        &self,
        project_id: i64,
        input: CanvasTextAssetRecordInput,
        now: NaiveDateTime,
    ) -> Result<CanvasTextAssetRecord, AppError> {
        self.canvas
            .upsert_canvas_text_asset_record(project_id, input, now)
            .await
    }

    pub(crate) async fn mark_canvas_generation_spec_status_record(
        &self,
        generation_spec_id: i64,
        status: &str,
    ) -> Result<(), AppError> {
        self.canvas
            .mark_canvas_generation_spec_status_record(generation_spec_id, status)
            .await
    }

    /// 画布整图运行：校验后将 workflow 标为 completed（节点执行仍由 Host 推进）。
    pub(crate) async fn complete_canvas_graph_workflow_validated(
        &self,
        workflow_run_id: i64,
    ) -> Result<a4n_domain::workflow::WorkflowRunSummary, AppError> {
        self.complete_workflow_run_validated(workflow_run_id).await
    }

    /// 画布节点独立 step run：校验后创建 workflow_run（RUNNING）。
    pub(crate) async fn begin_canvas_node_step_workflow_validated(
        &self,
        project_id: i64,
        graph_id: i64,
        mode: &str,
        step_key: &str,
        input_fingerprint_json: serde_json::Value,
        generation_package: Option<PackageId>,
    ) -> Result<a4n_domain::workflow::WorkflowRunSummary, AppError> {
        let input = crate::canvas::canvas_node_step_workflow_run_input(
            project_id,
            graph_id,
            mode,
            step_key,
            input_fingerprint_json,
        )
        .map_err(AppError::InvalidArgument)?;
        crate::workflow::validate_begin_workflow_run_input(&input)
            .map_err(AppError::InvalidArgument)?;
        let required_packages = canvas_generation_dependencies(generation_package)?;
        self.workflow
            .upsert_with_initiator(input, None, &required_packages)
            .await
    }
}

#[async_trait::async_trait]
impl CanvasPreviewApplicationPort for OrchestratorContext {
    async fn prepare_node(
        &self,
        input: CanvasPreviewNodeApplicationInput,
        worker: &dyn CanvasNodeWorkerPort,
    ) -> Result<CanvasNodeRequestPreview, AppError> {
        let prepared = worker
            .prepare_node(
                input.user_id,
                PrepareCanvasNodeInput {
                    target: CanvasNodeTarget {
                        project_id: input.project_id,
                        graph_id: input.graph_id,
                        node_id: input.node_id,
                    },
                    workflow_run_id: None,
                    expected_graph_version: None,
                    preparation: CanvasNodePreparation::Preview,
                },
            )
            .await?;
        match prepared.input {
            PreparedCanvasNodeInput::Image(image) => {
                Ok(CanvasNodeRequestPreview::Image(GenerateCanvasImageInput {
                    project_id: input.project_id,
                    graph_id: input.graph_id,
                    node_id: input.node_id,
                    workflow_run_id: None,
                    prompt: image.prompt,
                    config_id: image.config_id,
                    width: image.width,
                    height: image.height,
                    source_node_ids: image.source_node_ids,
                }))
            }
            PreparedCanvasNodeInput::Video { input: video, .. } => {
                Ok(CanvasNodeRequestPreview::Video(GenerateCanvasVideoInput {
                    user_id: input.user_id,
                    project_id: input.project_id,
                    graph_id: input.graph_id,
                    node_id: input.node_id,
                    workflow_run_id: None,
                    prompt: video.prompt,
                    negative_prompt: video.negative_prompt,
                    config_id: video.config_id,
                    width: video.width,
                    height: video.height,
                    duration_secs: video.duration_secs,
                    fps: video.fps,
                    first_frame_image_id: video.first_frame_image_id,
                    last_frame_image_id: video.last_frame_image_id,
                    reference_image_ids: video.reference_image_ids,
                    source_node_ids: video.source_node_ids,
                }))
            }
            PreparedCanvasNodeInput::LlmText => Ok(CanvasNodeRequestPreview::Llm(
                self.prepare_canvas_text_preview(input, prepared.graph_version, worker)
                    .await?,
            )),
            PreparedCanvasNodeInput::Editing(_) | PreparedCanvasNodeInput::Result(_) => Err(
                AppError::ConfigError("Canvas Worker 返回了预览不支持的节点".into()),
            ),
        }
    }
}

#[async_trait::async_trait]
impl CanvasGraphExecutionApplicationPort for OrchestratorContext {
    async fn commit_plan(
        &self,
        user_id: i64,
        plan: CanvasGraphPlan,
        initiator_package_id: Option<PackageId>,
    ) -> Result<PreparedCanvasGraphRun, AppError> {
        let required_packages = canvas_generation_dependencies(
            plan.runnable_nodes
                .iter()
                .filter_map(|node| node.kind.generation_package()),
        )?;
        let workflow_run_id = match plan.workflow {
            CanvasWorkflowPlan::Begin {
                business_key,
                input_fingerprint_json,
            } => {
                let input = crate::canvas::canvas_workflow_run_input(
                    plan.project_id,
                    plan.graph_id,
                    &plan.mode,
                    business_key,
                    input_fingerprint_json,
                    plan.next_step_key,
                );
                crate::workflow::validate_begin_workflow_run_input(&input)
                    .map_err(AppError::InvalidArgument)?;
                self.workflow
                    .upsert_with_initiator(input, initiator_package_id, &required_packages)
                    .await?
                    .id
            }
            CanvasWorkflowPlan::Resume { workflow_run_id } => {
                a4n_db::workflow::resume_workflow_run_with_step_summary(
                    self.database.executor(),
                    workflow_run_id,
                    plan.next_step_key.as_deref(),
                    &required_packages,
                )
                .await
                .map_err(crate::workflow::workflow_write_app_error)?;
                if plan.runnable_nodes.is_empty() {
                    self.complete_canvas_graph_workflow_validated(workflow_run_id)
                        .await?;
                }
                workflow_run_id
            }
        };
        Ok(PreparedCanvasGraphRun {
            workflow_run_id,
            user_id,
            project_id: plan.project_id,
            graph_id: plan.graph_id,
            graph_version: plan.graph_version,
            mode: plan.mode,
            runnable_nodes: plan.runnable_nodes,
        })
    }

    async fn run_prepared(
        &self,
        prepared: PreparedCanvasGraphRun,
        host_port: &dyn CanvasGraphExecutionHostPort,
    ) -> Result<a4n_api_contract::canvas::CanvasRunSummary, String> {
        self.run_prepared_canvas_graph_validated(prepared, host_port)
            .await
    }
}

fn canvas_generation_dependencies(
    packages: impl IntoIterator<Item = PackageId>,
) -> Result<BTreeSet<&'static str>, AppError> {
    let selected: BTreeSet<_> = packages.into_iter().map(PackageId::as_str).collect();
    if selected.is_empty() {
        return Ok(selected);
    }
    let requested = selected.into_iter().map(str::to_owned).collect::<Vec<_>>();
    let closure = a4n_process_catalog::resolve_capability_package_set(&requested)
        .map_err(AppError::ConfigError)?;
    Ok(closure
        .packages
        .iter()
        .filter_map(|id| PackageId::parse(id))
        .filter(|id| !id.is_required())
        .map(PackageId::as_str)
        .collect())
}

#[async_trait::async_trait]
impl CanvasGraphFailureApplicationPort for OrchestratorContext {
    async fn fail_unsubmitted(&self, workflow_run_id: i64, error: &str) -> Result<(), String> {
        self.fail_workflow_run_validated(workflow_run_id, error)
            .await
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}
