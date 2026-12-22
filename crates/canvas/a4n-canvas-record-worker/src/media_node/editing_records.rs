use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use a4n_api_contract::video::AssemblyClipRecord;
use a4n_canvas_record_worker_contract::{
    CANVAS_VIDEO_ASSEMBLY_BEGIN_OPERATION, CANVAS_VIDEO_FRAME_CREATE_OPERATION,
    CANVAS_VIDEO_FRAME_PREPARE_OPERATION,
    media_node::{
        BeginCanvasAssemblyInput, CanvasAssemblyPlan, CanvasFramePlan, CreateCanvasFrameInput,
        PrepareCanvasFrameInput,
    },
};
use a4n_db::{DbExecutor, video::read_models};
use a4n_domain::{
    image::IMAGE_TYPE_CANVAS_FRAME,
    media::{
        CreateGeneratedImageRecordDraftInput, CreateGeneratedVideoRecordDraftInput,
        GeneratedVideoRecord,
    },
    video_workflow::{
        VIDEO_STATUS_COMPLETED, VIDEO_TYPE_CANVAS_ASSEMBLY, WORKFLOW_MODE_CANVAS_ASSEMBLY,
    },
};
use a4n_storage::{ProjectPaths, canonicalize_data_file_path, data_file_record_facts};
use a4n_video::{assembly_media_properties, canvas_frame_timestamp};
use a4n_worker_contract::{WorkerEnvelope, WorkerFailure};
use a4n_worker_db_adapter::{map_database_error, map_video_db_error};
use axum::{Json, Router, extract::State, http::HeaderMap, response::Response, routing::post};
use chrono::Utc;
use serde_json::json;

use crate::{CanvasRecordWorker, ProjectAccessRole, WorkerState, dispatch};

pub(crate) fn routes() -> Router<WorkerState> {
    Router::new()
        .route(
            "/v1/commands/canvas.video.assembly.begin",
            post(begin_assembly),
        )
        .route(
            "/v1/commands/canvas.video.frame.prepare",
            post(prepare_frame),
        )
        .route("/v1/commands/canvas.video.frame.create", post(create_frame))
}

async fn begin_assembly(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<BeginCanvasAssemblyInput>>,
) -> Response {
    dispatch(
        state,
        headers,
        request,
        CANVAS_VIDEO_ASSEMBLY_BEGIN_OPERATION,
        |state, request| async move {
            let user_id = request.principal.require_user_id()?;
            request.require_project_scope(request.payload.project_id)?;
            CanvasRecordWorker { state }
                .begin_video_assembly(user_id, request.payload)
                .await
        },
    )
    .await
}

async fn prepare_frame(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<PrepareCanvasFrameInput>>,
) -> Response {
    dispatch(
        state,
        headers,
        request,
        CANVAS_VIDEO_FRAME_PREPARE_OPERATION,
        |state, request| async move {
            let user_id = request.principal.require_user_id()?;
            let input = request.payload;
            request.require_project_scope(input.project_id)?;
            state
                .verify_project_permission(input.project_id, user_id, ProjectAccessRole::Editor)
                .await?;
            let (source, source_path, timestamp) =
                frame_source(state.database.executor(), input).await?;
            Ok(CanvasFramePlan {
                source_path,
                source_updated_at: source.updated_at,
                timestamp,
            })
        },
    )
    .await
}

async fn create_frame(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<CreateCanvasFrameInput>>,
) -> Response {
    dispatch(
        state,
        headers,
        request,
        CANVAS_VIDEO_FRAME_CREATE_OPERATION,
        |state, request| async move {
            let user_id = request.principal.require_user_id()?;
            request.require_project_scope(request.payload.frame.project_id)?;
            CanvasRecordWorker { state }
                .create_video_frame(user_id, request.payload)
                .await
        },
    )
    .await
}

impl CanvasRecordWorker {
    async fn begin_video_assembly(
        &self,
        user_id: i64,
        input: BeginCanvasAssemblyInput,
    ) -> Result<CanvasAssemblyPlan, WorkerFailure> {
        if input.video_ids.is_empty() {
            return Err(WorkerFailure::invalid_request(
                "AssembleNode 至少需要一个视频片段",
            ));
        }
        let mut seen = HashSet::with_capacity(input.video_ids.len());
        for &video_id in &input.video_ids {
            if !seen.insert(video_id) {
                return Err(WorkerFailure::invalid_request(format!(
                    "AssembleNode 视频片段重复: {video_id}"
                )));
            }
        }
        let tx = self
            .begin_canvas_artifact_write(user_id, input.project_id)
            .await?;
        let mut videos = read_models::generated_videos_by_ids(&tx, &input.video_ids)
            .await
            .map_err(map_database_error)?
            .into_iter()
            .map(|video| (video.id, video))
            .collect::<HashMap<_, _>>();
        let mut clips = Vec::with_capacity(input.video_ids.len());
        for (index, &video_id) in input.video_ids.iter().enumerate() {
            let video = videos
                .remove(&video_id)
                .ok_or_else(|| WorkerFailure::not_found("视频不存在"))?;
            validate_canvas_source(&video, input.project_id, "AssembleNode")?;
            if video.status != VIDEO_STATUS_COMPLETED {
                return Err(WorkerFailure::invalid_request(format!(
                    "视频 #{video_id} 尚未完成，不能成片"
                )));
            }
            let file_path = source_path(&video)?;
            clips.push(AssemblyClipRecord {
                video_id,
                video_type: video.video_type,
                shot_number: i32::try_from(index + 1)
                    .map_err(|_| WorkerFailure::invalid_request("画布成片片段数量超出 i32 范围"))?,
                sort_order: index as f64,
                insert_after_video_id: None,
                file_path,
                duration_secs: video.duration_secs,
                width: video.width,
                height: video.height,
                fps: video.fps,
            });
        }
        let (width, height, fps, duration_secs) =
            assembly_media_properties(clips.iter().map(|clip| {
                (
                    clip.video_id,
                    clip.duration_secs,
                    clip.width,
                    clip.height,
                    clip.fps,
                )
            }))
            .map_err(WorkerFailure::invalid_request)?;
        let title = input
            .title
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("画布成片");
        let record = read_models::create_generated_video_record(
            &tx,
            CreateGeneratedVideoRecordDraftInput {
                project_id: input.project_id,
                chapter_id: None,
                video_type: VIDEO_TYPE_CANVAS_ASSEMBLY.into(),
                workflow_mode: Some(WORKFLOW_MODE_CANVAS_ASSEMBLY.into()),
                prompt: title.into(),
                negative_prompt: None,
                model: "ffmpeg".into(),
                width,
                height,
                duration_secs,
                fps,
                source_video_id: None,
                source_image_id: None,
                provider_job_id: None,
                metadata_json: Some(json!({
                    "canvas_assembly": {
                        "source_video_ids": input.video_ids,
                        "clip_count": clips.len(),
                        "assembled_at": Utc::now().to_rfc3339(),
                    },
                    "source": "video_canvas",
                })),
            },
        )
        .await
        .map_err(map_video_db_error)?;
        tx.commit().await.map_err(map_database_error)?;
        Ok(CanvasAssemblyPlan {
            record_id: record.id,
            clips,
            width,
            height,
            fps,
        })
    }

    async fn create_video_frame(
        &self,
        user_id: i64,
        input: CreateCanvasFrameInput,
    ) -> Result<i64, WorkerFailure> {
        let frame = input.frame;
        let tx = self
            .begin_canvas_artifact_write(user_id, frame.project_id)
            .await?;
        let (source, _, timestamp) = frame_source(&tx, frame).await?;
        if source.updated_at != input.source_updated_at {
            return Err(WorkerFailure::conflict("抽帧期间源视频已更新，请重新抽帧"));
        }
        let data_dir = self.state.data_dir.as_path();
        let path = canonicalize_data_file_path(data_dir, &input.file_path, "画布抽帧图片")
            .map_err(WorkerFailure::invalid_request)?;
        let (file_path, file_size) =
            data_file_record_facts(data_dir, &path, "画布抽帧图片", "画布抽帧图片")
                .map_err(WorkerFailure::invalid_request)?;
        let images_dir = ProjectPaths::new(Path::new(""), frame.project_id).images_dir();
        if Path::new(&file_path).parent() != Some(images_dir.as_path())
            || file_size <= 0
            || file_size != input.file_size
        {
            return Err(WorkerFailure::invalid_request(
                "画布抽帧图片目录或大小与输出记录不一致",
            ));
        }
        let image = read_models::create_generated_image_record(
            &tx,
            CreateGeneratedImageRecordDraftInput {
                project_id: frame.project_id,
                image_type: IMAGE_TYPE_CANVAS_FRAME.into(),
                file_path,
                prompt: format!("视频 #{} 画布抽帧 {}", source.id, frame.frame_kind),
                model: "ffmpeg".into(),
                width: source.width,
                height: source.height,
                file_size: Some(file_size),
                chapter_id: None,
                panel_id: None,
                metadata_json: Some(json!({
                    "canvas_frame": {
                        "source_video_id": source.id,
                        "frame_kind": frame.frame_kind,
                        "at_secs": timestamp,
                        "source_workflow_mode": source.workflow_mode,
                        "extracted_at": Utc::now().to_rfc3339(),
                    },
                    "source": "video_canvas",
                })),
                created_at: None,
            },
        )
        .await
        .map_err(map_video_db_error)?;
        tx.commit().await.map_err(map_database_error)?;
        Ok(image.id)
    }
}

async fn frame_source(
    db: &impl DbExecutor,
    input: PrepareCanvasFrameInput,
) -> Result<(GeneratedVideoRecord, String, f32), WorkerFailure> {
    let video = read_models::generated_video_by_id(db, input.video_id)
        .await
        .map_err(map_database_error)?
        .ok_or_else(|| WorkerFailure::not_found("视频不存在"))?;
    validate_canvas_source(&video, input.project_id, "ExtractFrameNode")?;
    let path = source_path(&video)?;
    if video.width <= 0 || video.height <= 0 {
        return Err(WorkerFailure::invalid_request(format!(
            "源视频尺寸无效：{}x{}",
            video.width, video.height
        )));
    }
    let timestamp = canvas_frame_timestamp(video.duration_secs, input.frame_kind, input.at_secs)
        .map_err(WorkerFailure::invalid_request)?;
    Ok((video, path, timestamp))
}

fn validate_canvas_source(
    video: &GeneratedVideoRecord,
    project_id: i64,
    operation: &str,
) -> Result<(), WorkerFailure> {
    if video.project_id != project_id {
        return Err(WorkerFailure::invalid_request(format!(
            "视频 #{} 不属于项目 {project_id}",
            video.id
        )));
    }
    if video.chapter_id.is_some() {
        return Err(WorkerFailure::invalid_request(format!(
            "{operation} 只支持项目级画布视频: {}",
            video.id
        )));
    }
    Ok(())
}

fn source_path(video: &GeneratedVideoRecord) -> Result<String, WorkerFailure> {
    video
        .file_path
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| WorkerFailure::invalid_request(format!("视频 #{} 缺少本地文件", video.id)))
}
