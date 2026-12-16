use a4n_canvas_contract::{CanvasNodeTarget, media_node::RegisterCanvasVideoGenerationInput};
use a4n_db::{
    DatabaseTransaction,
    canvas::lock_canvas_artifact_node,
    video::{
        read_models::{
            canvas_video_records_for_resume, create_generated_video_record_with_generation_run,
        },
        started_video_generation_run_input,
    },
};
use a4n_domain::{
    media::{CreateGeneratedVideoRecordDraftInput, GeneratedVideoRecord},
    video_workflow::{VIDEO_TYPE_CANVAS, WORKFLOW_MODE_CANVAS_VIDEO},
};
use a4n_worker_db_adapter::{map_database_error, map_video_db_error};
use serde_json::{Value, json};

use crate::{
    CanvasRecordWorker, WorkerFailure, artifact_checkpoint::active_canvas_artifact_step,
    canvas_db_error,
};

impl CanvasRecordWorker {
    pub async fn register_video_generation(
        &self,
        user_id: i64,
        input: RegisterCanvasVideoGenerationInput,
    ) -> Result<GeneratedVideoRecord, WorkerFailure> {
        let target = input.target;
        let tx = self
            .begin_canvas_artifact_write(user_id, target.project_id)
            .await?;
        let checkpoint =
            active_canvas_video_node(&tx, target, input.workflow_run_id, input.graph_version)
                .await?;
        let request = input.request;
        if input.config_id <= 0
            || input.provider_backend.trim().is_empty()
            || request.model.trim().is_empty()
            || request.prompt.trim().is_empty()
            || request.duration_secs <= 0
            || request.fps <= 0
        {
            return Err(WorkerFailure::invalid_request(
                "画布视频执行配置和提示词必须有效",
            ));
        }
        request
            .validate_dimensions()
            .map_err(WorkerFailure::invalid_request)?;
        if checkpoint["user_id"].as_i64() != Some(user_id)
            || checkpoint["config_id"]
                .as_i64()
                .is_some_and(|id| id != input.config_id)
            || checkpoint["prompt"].as_str() != Some(request.prompt.as_str())
            || checkpoint["negative_prompt"].as_str() != request.negative_prompt.as_deref()
            || checkpoint["width"].as_i64() != Some(i64::from(request.width))
            || checkpoint["height"].as_i64() != Some(i64::from(request.height))
            || checkpoint["duration_secs"].as_i64() != Some(i64::from(request.duration_secs))
            || checkpoint["fps"].as_i64() != Some(i64::from(request.fps))
        {
            return Err(WorkerFailure::conflict(
                "画布视频请求与当前节点检查点不一致",
            ));
        }
        if !canvas_video_records_for_resume(
            &tx,
            target.project_id,
            target.graph_id,
            target.node_id,
            input.workflow_run_id,
        )
        .await
        .map_err(map_database_error)?
        .is_empty()
        {
            return Err(WorkerFailure::conflict(
                "当前画布节点已有视频任务，请恢复原任务",
            ));
        }
        let snapshot = json!({
            "config_id": input.config_id,
            "provider_backend": input.provider_backend,
            "model": request.model,
            "request": request,
        });
        let video = CreateGeneratedVideoRecordDraftInput {
            project_id: target.project_id,
            chapter_id: None,
            video_type: VIDEO_TYPE_CANVAS.to_string(),
            workflow_mode: Some(WORKFLOW_MODE_CANVAS_VIDEO.to_string()),
            prompt: request.prompt,
            negative_prompt: request.negative_prompt,
            model: request.model,
            width: request.width,
            height: request.height,
            duration_secs: request.duration_secs as f32,
            fps: request.fps,
            source_video_id: None,
            source_image_id: checkpoint["first_frame_image_id"].as_i64(),
            provider_job_id: None,
            metadata_json: Some(json!({
                "canvas": {
                    "graph_id": target.graph_id,
                    "node_id": target.node_id,
                    "workflow_run_id": input.workflow_run_id,
                    "source_node_ids": checkpoint["source_node_ids"],
                },
                "config_id": input.config_id,
                "first_frame_image_id": checkpoint["first_frame_image_id"],
                "last_frame_image_id": checkpoint["last_frame_image_id"],
                "reference_image_ids": checkpoint["reference_image_ids"],
                "provider_request_snapshot": snapshot,
                "runtime_config_snapshot": input.runtime_config_snapshot,
            })),
        };
        let generation_run = started_video_generation_run_input(
            &video,
            "generate_canvas_video",
            "画布视频 provider 生成",
            input.provider_backend,
            Some("canvas_video_prompt"),
            snapshot,
        );
        let video = create_generated_video_record_with_generation_run(&tx, video, generation_run)
            .await
            .map_err(map_video_db_error)?;
        tx.commit().await.map_err(map_database_error)?;
        Ok(video)
    }
}

pub(super) async fn active_canvas_video_node(
    tx: &DatabaseTransaction,
    target: CanvasNodeTarget,
    workflow_run_id: i64,
    graph_version: i32,
) -> Result<Value, WorkerFailure> {
    let active = active_canvas_artifact_step(tx, target, workflow_run_id, graph_version).await?;
    let node = lock_canvas_artifact_node(
        tx,
        target.project_id,
        target.graph_id,
        target.node_id,
        graph_version,
    )
    .await
    .map_err(canvas_db_error)?;
    if active.current_step_key != active.step_key || node.node_kind != "GenerateVideoNode" {
        return Err(WorkerFailure::conflict(
            "视频记录必须由当前画布视频生成节点写入",
        ));
    }
    Ok(active.input)
}
