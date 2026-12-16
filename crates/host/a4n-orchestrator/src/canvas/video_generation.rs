use a4n_api_contract::canvas::CanvasRunSummary;
use a4n_canvas_contract::{
    CanvasNodeTarget, CanvasNodeWorkerPort, CanvasVideoNodeApplicationInput,
    GenerateCanvasVideoInput,
    media_node::{
        CanvasMediaArtifactAction, CanvasNodePreparation, CanvasVideoNodeInput,
        PrepareCanvasNodeInput, PreparedCanvasNodeInput, PublishCanvasVideoFileInput,
        RegisterCanvasVideoGenerationInput, canvas_video_publication_cleanup_key,
    },
};
use a4n_canvas_host_contract::{
    CanvasVideoGenerationHostPort, CanvasVideoNodeApplicationPort, CanvasVideoProviderInput,
};
use a4n_db::{
    TransactionTrait,
    cleanup_outbox::{
        FileArtifactCleanupPayload, lock_file_artifact_cleanup_reservation,
        reserve_file_artifact_cleanup,
    },
};
use a4n_domain::media::GeneratedVideoRecord;
use a4n_domain::video_workflow::{
    VIDEO_STATUS_CANCELLED, VIDEO_STATUS_INTERRUPTED, VIDEO_STATUS_RUNNING,
    is_terminal_video_status,
};
use a4n_error::AppError;
use a4n_provider_contract::VideoProviderConfig;
use a4n_video::{VideoGenerationRequest, VideoGenerationResult};
use a4n_video_host_contract::{
    CanvasVideoImageInput, CanvasVideoPreviewHostPort, CanvasVideoRequestPreview,
    VideoProviderValidationMode,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    OrchestratorContext,
    canvas::CanvasNodeRunHandle,
    project::ProjectSourceMode,
    video::{VideoProviderPollOutcome, VideoProviderPollScope},
    workflow::{WORKFLOW_STATUS_COMPLETED, WORKFLOW_STATUS_FAILED, WORKFLOW_STATUS_RUNNING},
};

impl OrchestratorContext {
    pub async fn preview_canvas_video_request_validated(
        &self,
        input: GenerateCanvasVideoInput,
        host_port: &dyn CanvasVideoPreviewHostPort,
    ) -> Result<CanvasVideoRequestPreview, AppError> {
        self.verify_project_permission(
            input.project_id,
            input.user_id,
            a4n_domain::collaboration::ProjectAccessRole::Editor,
        )
        .await?;
        self.require_canvas_project(input.project_id).await?;
        let video_input = CanvasVideoNodeInput {
            prompt: input.prompt,
            negative_prompt: input.negative_prompt,
            config_id: input.config_id,
            width: input.width,
            height: input.height,
            duration_secs: input.duration_secs,
            fps: input.fps,
            first_frame_image_id: input.first_frame_image_id,
            last_frame_image_id: input.last_frame_image_id,
            reference_image_ids: input.reference_image_ids,
            source_node_ids: input.source_node_ids,
            canvas_text_asset_id: None,
        };
        let (config, request) = prepare_canvas_video_request(
            host_port,
            input.user_id,
            input.project_id,
            &video_input,
            VideoProviderValidationMode::Preview,
        )
        .await?;
        Ok(CanvasVideoRequestPreview {
            config_id: config.id,
            provider_backend: config.backend,
            model: config.model,
            graph_id: input.graph_id,
            node_id: input.node_id,
            request,
        })
    }
}

#[async_trait::async_trait]
impl CanvasVideoNodeApplicationPort for OrchestratorContext {
    async fn run_video(
        &self,
        input: CanvasVideoNodeApplicationInput,
        worker: &dyn CanvasNodeWorkerPort,
        host_port: &dyn CanvasVideoGenerationHostPort,
    ) -> Result<CanvasRunSummary, AppError> {
        let prepared = worker
            .prepare_node(
                input.user_id,
                PrepareCanvasNodeInput {
                    target: CanvasNodeTarget {
                        project_id: input.project_id,
                        graph_id: input.graph_id,
                        node_id: input.node_id,
                    },
                    workflow_run_id: input.shared_run.map(|run| run.workflow_run_id),
                    expected_graph_version: input.shared_run.map(|run| run.graph_version),
                    preparation: CanvasNodePreparation::GenerateVideo,
                },
            )
            .await?;
        let PreparedCanvasNodeInput::Video {
            input: video_input,
            resume_video,
        } = prepared.input
        else {
            return Err(AppError::ConfigError(
                "Canvas Worker 返回的视频节点类型不一致".into(),
            ));
        };
        let step_key = crate::canvas::canvas_node_step_key(input.node_id)
            .map_err(AppError::InvalidArgument)?;
        let (request, execution) = match resume_video {
            Some(video) => (
                canvas_video_resume_request(&video, &video_input)?,
                CanvasVideoExecution::Resume(*video),
            ),
            None => {
                let (config, request) = prepare_canvas_video_request(
                    host_port,
                    input.user_id,
                    input.project_id,
                    &video_input,
                    VideoProviderValidationMode::Generate,
                )
                .await?;
                (request, CanvasVideoExecution::Submit(config))
            }
        };
        let input_json = json!({
            "user_id": input.user_id,
            "project_id": input.project_id,
            "graph_id": input.graph_id,
            "node_id": input.node_id,
            "workflow_run_id": Value::Null,
            "prompt": request.prompt,
            "negative_prompt": request.negative_prompt,
            "config_id": video_input.config_id,
            "width": request.width,
            "height": request.height,
            "duration_secs": request.duration_secs,
            "fps": request.fps,
            "first_frame_image_id": video_input.first_frame_image_id,
            "last_frame_image_id": video_input.last_frame_image_id,
            "reference_image_ids": video_input.reference_image_ids,
            "canvas_text_asset_id": video_input.canvas_text_asset_id,
            "source_node_ids": video_input.source_node_ids,
        });
        let mut lifecycle = self
            .start_canvas_node_execution(
                input.project_id,
                input.graph_id,
                prepared.graph_version,
                &input.mode,
                step_key,
                input_json,
                input.shared_run.map(|run| CanvasNodeRunHandle {
                    workflow_run_id: run.workflow_run_id,
                    finalize_on_success: run.finalize_on_success,
                    graph_version: run.graph_version,
                }),
            )
            .await?;
        let result = async {
            let started = worker
                .apply_media_artifact(
                    input.user_id,
                    lifecycle.media_artifact_input(input.node_id, CanvasMediaArtifactAction::Begin),
                )
                .await?;
            lifecycle.generation_spec_id = Some(started.generation_spec_id);
            let outcome = match execution {
                CanvasVideoExecution::Resume(video) => {
                    if self
                        .canvas_workflow_cancellation_reason(lifecycle.run.workflow_run_id)
                        .await?
                        .is_some()
                    {
                        return Err(AppError::Cancelled);
                    }
                    self.resume_canvas_video_generation(input.user_id, host_port, video)
                        .await?
                }
                CanvasVideoExecution::Submit(config) => {
                    self.submit_canvas_video_generation(
                        &input,
                        lifecycle.run,
                        config,
                        request,
                        worker,
                        host_port,
                    )
                    .await?
                }
            };
            let video = match outcome {
                CanvasVideoResult::Saved(video) => video,
                CanvasVideoResult::Provider(video, result) => {
                    self.complete_canvas_video_result(
                        host_port,
                        worker,
                        input.user_id,
                        CanvasVideoFileInput {
                            target: CanvasNodeTarget {
                                project_id: input.project_id,
                                graph_id: input.graph_id,
                                node_id: input.node_id,
                            },
                            workflow_run_id: lifecycle.run.workflow_run_id,
                            graph_version: lifecycle.run.graph_version,
                            provider_result: &result,
                        },
                        &video,
                    )
                    .await?
                }
            };
            self.finish_canvas_video_generation(&lifecycle, &input, worker, video)
                .await
        }
        .await;

        match result {
            Ok(summary) => Ok(summary),
            Err(primary) => self.finish_canvas_node_error(lifecycle, primary).await,
        }
    }
}

impl OrchestratorContext {
    async fn submit_canvas_video_generation(
        &self,
        input: &CanvasVideoNodeApplicationInput,
        run: CanvasNodeRunHandle,
        config: VideoProviderConfig,
        request: VideoGenerationRequest,
        worker: &dyn CanvasNodeWorkerPort,
        host_port: &dyn CanvasVideoGenerationHostPort,
    ) -> Result<CanvasVideoResult, AppError> {
        self.ensure_video_capacity(&config).await?;
        let workflow_run_id = run.workflow_run_id;
        let video = worker
            .register_video_generation(
                input.user_id,
                RegisterCanvasVideoGenerationInput {
                    target: CanvasNodeTarget {
                        project_id: input.project_id,
                        graph_id: input.graph_id,
                        node_id: input.node_id,
                    },
                    workflow_run_id,
                    graph_version: run.graph_version,
                    config_id: config.id,
                    provider_backend: config.backend.clone(),
                    request: request.clone(),
                    runtime_config_snapshot: host_port.runtime_config_snapshot(),
                },
            )
            .await?;
        if let Err(error) = self.ensure_created_video_capacity(&config, video.id).await {
            return self
                .mark_generated_video_failed_validated(video.id, None, &error.to_string())
                .await
                .map(CanvasVideoResult::Saved);
        }
        if self
            .canvas_workflow_cancellation_reason(workflow_run_id)
            .await?
            .is_some()
        {
            self.cancel_canvas_video_record(&video, "画布运行已取消，视频未提交 provider")
                .await?;
            return Err(AppError::Cancelled);
        }
        let result = host_port
            .submit_canvas_video(CanvasVideoProviderInput {
                user_id: input.user_id,
                project_id: input.project_id,
                workflow_run_id,
                config: config.clone(),
                request,
            })
            .await;
        self.apply_canvas_video_provider_result(host_port, &config, video, result)
            .await
    }

    async fn resume_canvas_video_generation(
        &self,
        user_id: i64,
        host_port: &dyn CanvasVideoGenerationHostPort,
        video: GeneratedVideoRecord,
    ) -> Result<CanvasVideoResult, AppError> {
        if video.status == WORKFLOW_STATUS_COMPLETED {
            return Ok(CanvasVideoResult::Saved(video));
        }
        let Some(job_id) =
            crate::video::normalized_provider_job_id(video.provider_job_id.as_deref())
                .map(str::to_owned)
        else {
            let message = "视频已登记供应商执行，但提交结果未保存，请先核对供应商任务";
            if !is_terminal_video_status(&video.status) {
                self.mark_generated_video_interrupted_validated(video.id, None, message)
                    .await?;
            }
            return Err(AppError::InvalidState {
                current: format!("generated_video_id={}", video.id),
                operation: message.to_string(),
            });
        };
        if video.status == WORKFLOW_STATUS_FAILED {
            return Ok(CanvasVideoResult::Saved(video));
        }
        if video.status == VIDEO_STATUS_CANCELLED {
            return Err(AppError::InvalidState {
                current: format!("cancelled_generated_video_id={}", video.id),
                operation: "恢复已提交的画布视频".to_string(),
            });
        }
        let config = self.restore_video_execution(video.id).await?;
        config
            .identity
            .validate_caller(Some(user_id))
            .map_err(AppError::Forbidden)?;
        let snapshot = video
            .metadata_json
            .as_ref()
            .and_then(|value| value.get("provider_request_snapshot"));
        if !snapshot.is_some_and(|snapshot| {
            snapshot["config_id"].as_i64() == Some(config.id)
                && snapshot["provider_backend"].as_str() == Some(config.backend.as_str())
                && snapshot["model"].as_str() == Some(config.model.as_str())
        }) {
            return Err(AppError::InvalidState {
                current: format!("generated_video_id={}", video.id),
                operation: "视频请求快照和原执行配置不一致".to_string(),
            });
        }
        self.wait_for_canvas_video_job_completion(host_port, &config, video, &job_id)
            .await
    }

    async fn apply_canvas_video_provider_result(
        &self,
        host_port: &dyn CanvasVideoGenerationHostPort,
        config: &VideoProviderConfig,
        video: GeneratedVideoRecord,
        result: Result<VideoGenerationResult, AppError>,
    ) -> Result<CanvasVideoResult, AppError> {
        match result {
            Ok(result) if !result.bytes.is_empty() => {
                Ok(CanvasVideoResult::Provider(video, result))
            }
            Ok(result) => {
                let Some(job_id) = result
                    .provider_job_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                else {
                    return self
                        .mark_generated_video_failed_validated(
                            video.id,
                            None,
                            "画布视频 provider 未返回文件或任务 ID",
                        )
                        .await
                        .map(CanvasVideoResult::Saved);
                };
                let video = self
                    .mark_generated_video_job_and_prompt_validated(
                        video.id,
                        job_id,
                        Some(result.metadata),
                        None,
                    )
                    .await?;
                self.wait_for_canvas_video_job_completion(host_port, config, video, job_id)
                    .await
            }
            Err(AppError::Cancelled) => {
                self.cancel_canvas_video_record(&video, "画布视频生成已取消")
                    .await?;
                Err(AppError::Cancelled)
            }
            Err(error) => self
                .mark_generated_video_failed_validated(video.id, None, &error.to_string())
                .await
                .map(CanvasVideoResult::Saved),
        }
    }

    async fn complete_canvas_video_result(
        &self,
        host_port: &dyn CanvasVideoGenerationHostPort,
        worker: &dyn CanvasNodeWorkerPort,
        user_id: i64,
        input: CanvasVideoFileInput<'_>,
        video: &GeneratedVideoRecord,
    ) -> Result<GeneratedVideoRecord, AppError> {
        if self
            .canvas_workflow_cancellation_reason(input.workflow_run_id)
            .await?
            .is_some()
        {
            self.cancel_canvas_video_record(video, "画布运行已取消，视频结果不再写入")
                .await?;
            return Err(AppError::Cancelled);
        }
        let files = match host_port.prepare_canvas_video_file(
            input.target.project_id,
            video.id,
            &input.provider_result.format,
        ) {
            Ok(files) => files,
            Err(error) => {
                return self
                    .mark_generated_video_failed_validated(video.id, None, &error.to_string())
                    .await;
            }
        };
        let expected_file_size = i64::try_from(input.provider_result.bytes.len())
            .map_err(|_| AppError::InvalidArgument("画布视频过大，无法记录文件大小".into()))?;
        let db = self.database.connection();
        let cleanup_id = reserve_file_artifact_cleanup(
            db,
            canvas_video_publication_cleanup_key(&files.final_path),
            FileArtifactCleanupPayload::new(
                input.target.project_id,
                vec![files.staging_path.clone(), files.final_path],
            ),
        )
        .await?;
        let tx = db.begin().await?;
        lock_file_artifact_cleanup_reservation(&tx, cleanup_id).await?;
        let write =
            host_port.write_canvas_video_file(&files.staging_path, &input.provider_result.bytes);
        tx.commit().await?;
        if let Err(error) = write {
            return self
                .mark_generated_video_failed_validated(video.id, None, &error.to_string())
                .await;
        }
        let probe = host_port
            .probe_canvas_video_file(&files.staging_path)
            .await?;
        worker
            .publish_video_file(
                user_id,
                PublishCanvasVideoFileInput {
                    target: input.target,
                    workflow_run_id: input.workflow_run_id,
                    graph_version: input.graph_version,
                    video_id: video.id,
                    staging_path: files.staging_path,
                    expected_file_size,
                    probe,
                    provider_metadata: input.provider_result.metadata.clone(),
                },
            )
            .await
    }

    async fn wait_for_canvas_video_job_completion(
        &self,
        host_port: &dyn CanvasVideoGenerationHostPort,
        config: &VideoProviderConfig,
        mut video: GeneratedVideoRecord,
        job_id: &str,
    ) -> Result<CanvasVideoResult, AppError> {
        let workflow_run_id = canvas_video_workflow_run_id(&video)?;
        if video.status == VIDEO_STATUS_INTERRUPTED {
            video = self
                .update_generated_video_waiting_status_validated(
                    video.id,
                    None,
                    VIDEO_STATUS_RUNNING,
                )
                .await?;
        }
        self.mark_video_provider_workflow_validated(&video, WORKFLOW_STATUS_RUNNING, true, None)
            .await?;
        let scope = VideoProviderPollScope::Canvas { workflow_run_id };
        match self
            .wait_for_video_provider_result(host_port, &mut video, config, None, job_id, scope)
            .await?
        {
            VideoProviderPollOutcome::Completed(result) => {
                Ok(CanvasVideoResult::Provider(video, result))
            }
            VideoProviderPollOutcome::Failed(message) => self
                .mark_generated_video_failed_validated(video.id, None, &message)
                .await
                .map(CanvasVideoResult::Saved),
            VideoProviderPollOutcome::Cancelled { result_arrived } => {
                let message = if result_arrived {
                    "画布运行已取消，视频 provider 结果不再写入画布运行"
                } else {
                    "画布运行已取消，视频 provider 轮询已停止"
                };
                self.interrupt_video_provider_job(&video, None, message)
                    .await?;
                Err(AppError::Cancelled)
            }
            VideoProviderPollOutcome::Interrupted(message) => {
                self.interrupt_video_provider_job(&video, None, &message)
                    .await?;
                Err(AppError::InvalidState {
                    current: format!("generated_video_id={}", video.id),
                    operation: message,
                })
            }
        }
    }

    async fn cancel_canvas_video_record(
        &self,
        video: &GeneratedVideoRecord,
        message: &str,
    ) -> Result<(), AppError> {
        if crate::video::normalized_provider_job_id(video.provider_job_id.as_deref()).is_some() {
            self.interrupt_video_provider_job(video, None, message)
                .await
                .map(|_| ())
        } else {
            self.mark_generated_video_cancelled_validated(video.id, None, message)
                .await
                .map(|_| ())
        }
    }

    async fn finish_canvas_video_generation(
        &self,
        lifecycle: &crate::canvas::CanvasNodeLifecycle,
        input: &CanvasVideoNodeApplicationInput,
        worker: &dyn CanvasNodeWorkerPort,
        video: GeneratedVideoRecord,
    ) -> Result<CanvasRunSummary, AppError> {
        let generation_spec_id = lifecycle
            .generation_spec_id
            .ok_or_else(|| AppError::ConfigError("画布视频节点运行缺少生成规格".into()))?;
        match video.status.as_str() {
            WORKFLOW_STATUS_FAILED => {
                let error = video
                    .error_message
                    .as_deref()
                    .filter(|message| !message.trim().is_empty())
                    .ok_or_else(|| AppError::InvalidState {
                        current: format!("failed_generated_video_without_error:{}", video.id),
                        operation: "完成画布视频生成".to_string(),
                    })?
                    .to_string();
                self.mark_video_provider_workflow_validated(
                    &video,
                    WORKFLOW_STATUS_FAILED,
                    true,
                    Some(&error),
                )
                .await?;
                self.mark_canvas_generation_spec_status_record(
                    generation_spec_id,
                    WORKFLOW_STATUS_FAILED,
                )
                .await?;
                self.record_canvas_node_checkpoint(
                    lifecycle.run.workflow_run_id,
                    lifecycle.step_key.clone(),
                    WORKFLOW_STATUS_FAILED,
                    lifecycle.input_json.clone(),
                    Some(json!({
                        "generated_video_id": video.id,
                        "status": video.status,
                        "generation_spec_id": generation_spec_id,
                    })),
                    Some(error.clone()),
                    true,
                )
                .await?;
                let failed = self
                    .fail_workflow_run_validated(lifecycle.run.workflow_run_id, &error)
                    .await?;
                Ok(CanvasRunSummary {
                    workflow_run_id: failed.id,
                    project_id: lifecycle.project_id,
                    graph_id: lifecycle.graph_id,
                    mode: lifecycle.mode.clone(),
                    status: failed.status,
                    error_message: Some(error),
                })
            }
            WORKFLOW_STATUS_RUNNING => {
                self.record_canvas_node_checkpoint(
                    lifecycle.run.workflow_run_id,
                    lifecycle.step_key.clone(),
                    WORKFLOW_STATUS_RUNNING,
                    lifecycle.input_json.clone(),
                    Some(json!({
                        "generated_video_id": video.id,
                        "status": video.status,
                        "provider_job_id": video.provider_job_id,
                        "generation_spec_id": generation_spec_id,
                    })),
                    None,
                    false,
                )
                .await?;
                Ok(CanvasRunSummary {
                    workflow_run_id: lifecycle.run.workflow_run_id,
                    project_id: lifecycle.project_id,
                    graph_id: lifecycle.graph_id,
                    mode: lifecycle.mode.clone(),
                    status: WORKFLOW_STATUS_RUNNING.to_string(),
                    error_message: None,
                })
            }
            WORKFLOW_STATUS_COMPLETED => {
                self.complete_generated_video_provider_runs_validated(&video)
                    .await?;
                self.mark_video_provider_workflow_validated(
                    &video,
                    WORKFLOW_STATUS_COMPLETED,
                    false,
                    None,
                )
                .await?;
                self.finish_canvas_media_node(
                    lifecycle,
                    worker,
                    input.user_id,
                    input.node_id,
                    video.id,
                )
                .await
            }
            other => Err(AppError::InvalidState {
                current: format!("generated_video_status={other}"),
                operation: format!("画布视频生成返回未知状态: {}", video.id),
            }),
        }
    }

    async fn require_canvas_project(&self, project_id: i64) -> Result<(), AppError> {
        let project = self
            .project_by_id(project_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("项目不存在: {project_id}")))?;
        if project.project_kind != a4n_db::project::PROJECT_KIND_CANVAS {
            return Err(AppError::InvalidArgument(
                "GenerateVideoNode 当前只支持独立画布项目".to_string(),
            ));
        }
        if project
            .source_mode()
            .map_err(|error| AppError::InvalidArgument(format!("项目 {project_id}: {error}")))?
            != ProjectSourceMode::Freeform
        {
            return Err(AppError::InvalidArgument(
                "GenerateVideoNode 当前只支持独立画布项目".to_string(),
            ));
        }
        Ok(())
    }
}

fn canvas_video_workflow_run_id(video: &GeneratedVideoRecord) -> Result<i64, AppError> {
    video
        .metadata_json
        .as_ref()
        .and_then(|metadata| metadata.get("canvas"))
        .and_then(|canvas| canvas.get("workflow_run_id"))
        .and_then(Value::as_i64)
        .ok_or_else(|| AppError::InvalidState {
            current: format!("generated_video_id={}", video.id),
            operation: "画布视频记录缺少 workflow_run_id".to_string(),
        })
}

enum CanvasVideoExecution {
    Resume(GeneratedVideoRecord),
    Submit(VideoProviderConfig),
}

enum CanvasVideoResult {
    Saved(GeneratedVideoRecord),
    Provider(GeneratedVideoRecord, VideoGenerationResult),
}

struct CanvasVideoFileInput<'a> {
    target: CanvasNodeTarget,
    workflow_run_id: i64,
    graph_version: i32,
    provider_result: &'a VideoGenerationResult,
}

fn canvas_video_resume_request(
    video: &GeneratedVideoRecord,
    input: &CanvasVideoNodeInput,
) -> Result<VideoGenerationRequest, AppError> {
    let invalid = || AppError::InvalidState {
        current: format!("generated_video_id={}", video.id),
        operation: "视频请求快照与画布节点的原输入不一致".to_string(),
    };
    let metadata = video.metadata_json.as_ref().ok_or_else(invalid)?;
    let snapshot = metadata
        .get("provider_request_snapshot")
        .ok_or_else(invalid)?;
    let request =
        VideoGenerationRequest::deserialize(&snapshot["request"]).map_err(|_| invalid())?;
    let config_id = snapshot["config_id"]
        .as_i64()
        .filter(|id| *id > 0)
        .ok_or_else(invalid)?;
    if metadata["config_id"].as_i64() != Some(config_id)
        || input.config_id.is_some_and(|id| id != config_id)
        || snapshot["model"].as_str() != Some(request.model.as_str())
        || request.model != video.model
        || request.prompt != input.prompt.trim()
        || request.negative_prompt.as_deref() != normalized_negative_prompt(input)
        || input.width.is_some_and(|width| request.width != width)
        || input.height.is_some_and(|height| request.height != height)
        || input
            .duration_secs
            .is_some_and(|duration| request.duration_secs != duration)
        || input.fps.is_some_and(|fps| request.fps != fps)
        || metadata["first_frame_image_id"] != json!(input.first_frame_image_id)
        || metadata["last_frame_image_id"] != json!(input.last_frame_image_id)
        || metadata["reference_image_ids"] != json!(input.reference_image_ids)
        || metadata["canvas"]["source_node_ids"] != json!(input.source_node_ids)
    {
        return Err(invalid());
    }
    Ok(request)
}

fn normalized_negative_prompt(input: &CanvasVideoNodeInput) -> Option<&str> {
    input
        .negative_prompt
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

async fn prepare_canvas_video_request(
    host_port: &dyn CanvasVideoPreviewHostPort,
    user_id: i64,
    project_id: i64,
    input: &CanvasVideoNodeInput,
    mode: VideoProviderValidationMode,
) -> Result<(VideoProviderConfig, VideoGenerationRequest), AppError> {
    let config = host_port
        .resolve_video_config_for_preview(input.config_id)
        .await?;
    let duration_secs = input.duration_secs.unwrap_or(config.default_duration_secs);
    crate::video::validate_video_duration_for_provider_config_secs(&config, duration_secs)
        .map_err(AppError::InvalidArgument)?;
    let width = input.width.unwrap_or(config.default_width);
    let height = input.height.unwrap_or(config.default_height);
    if width <= 0 || height <= 0 {
        return Err(AppError::InvalidArgument(
            "画布视频宽高必须为正整数".to_string(),
        ));
    }
    let fps = input.fps.unwrap_or(config.default_fps);
    if fps <= 0 {
        return Err(AppError::InvalidArgument(
            "画布视频 fps 必须为正整数".to_string(),
        ));
    }
    let prompt = input.prompt.trim().to_string();
    if prompt.is_empty() {
        return Err(AppError::InvalidArgument(
            "GenerateVideoNode 缺少有效 prompt 输入".to_string(),
        ));
    }
    let first_frame_image_id = input.first_frame_image_id;
    let last_frame_image_id = input.last_frame_image_id;
    let reference_image_ids = input.reference_image_ids.clone();
    let images = host_port
        .resolve_canvas_video_images_for_preview(CanvasVideoImageInput {
            user_id,
            project_id,
            backend: config.backend.clone(),
            mode,
            first_frame_image_id,
            last_frame_image_id,
            reference_image_ids: reference_image_ids.clone(),
        })
        .await?;
    let request = VideoGenerationRequest {
        prompt,
        negative_prompt: normalized_negative_prompt(input).map(str::to_string),
        width,
        height,
        duration_secs,
        fps,
        model: config.model.clone(),
        media: a4n_video::VideoMediaInput::from_images(
            images.first_frame_image_url,
            images.last_frame_image_url,
            images.reference_image_urls,
        )
        .map_err(AppError::InvalidArgument)?,
    };
    Ok((config, request))
}
