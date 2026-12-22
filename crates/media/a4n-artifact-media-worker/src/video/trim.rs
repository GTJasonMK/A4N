use a4n_api_contract::video::VideoTrimPlan;
use a4n_domain::{
    media::CreateGeneratedVideoRecordDraftInput,
    video_workflow::{
        VIDEO_TYPE_TRIMMED_CLIP, WORKFLOW_MODE_CANVAS_TRIM, is_assembly_video_workflow_mode,
        is_generated_video_workflow_mode,
    },
};
use a4n_video::{is_canvas_video_record_fields, trimmed_video_metadata, validate_video_trim_range};
use a4n_worker_db_adapter::map_video_db_error;

use super::*;

pub(super) async fn prepare_trim(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<PrepareVideoTrimInput>>,
) -> Response {
    a4n_worker_runtime::worker_command_response(
        authorized(&state, &headers),
        request,
        |request| async move {
            let user_id = command_user(&request, VIDEO_PREPARE_TRIM_OPERATION)?;
            let input = request.payload;
            let source = state
                .video_for_editor(user_id, request.project_id, input.video_id)
                .await?;
            trim_workflow_mode(&source, input.start_secs, input.end_secs)?;
            Ok(VideoTrimPlan {
                source: generated_video_summary(&source),
                start_secs: input.start_secs,
                end_secs: input.end_secs,
            })
        },
        unauthorized,
    )
    .await
}

pub(super) async fn create_trimmed_record(
    State(state): State<WorkerState>,
    headers: HeaderMap,
    Json(request): Json<WorkerEnvelope<CreateTrimmedVideoInput>>,
) -> Response {
    a4n_worker_runtime::worker_command_response(
        authorized(&state, &headers),
        request,
        |request| async move {
            let user_id = command_user(&request, VIDEO_CREATE_TRIMMED_OPERATION)?;
            request.require_project_scope(request.payload.project_id)?;
            state.create_trimmed_video(user_id, request.payload).await
        },
        unauthorized,
    )
    .await
}

impl WorkerState {
    async fn create_trimmed_video(
        &self,
        user_id: i64,
        input: CreateTrimmedVideoInput,
    ) -> Result<GeneratedVideoSummary, WorkerFailure> {
        let source = self
            .video_for_editor(user_id, Some(input.project_id), input.source_video_id)
            .await?;
        let workflow_mode =
            trim_workflow_mode(&source, input.start_secs, input.end_secs)?.to_string();
        let record = read_models::create_generated_video_record(
            self.db.executor(),
            CreateGeneratedVideoRecordDraftInput {
                project_id: source.project_id,
                chapter_id: source.chapter_id,
                video_type: VIDEO_TYPE_TRIMMED_CLIP.to_string(),
                workflow_mode: Some(workflow_mode),
                prompt: source.prompt,
                negative_prompt: source.negative_prompt,
                model: source.model,
                width: source.width,
                height: source.height,
                duration_secs: input.end_secs - input.start_secs,
                fps: source.fps,
                source_video_id: Some(source.id),
                source_image_id: source.source_image_id,
                provider_job_id: None,
                metadata_json: Some(trimmed_video_metadata(
                    source.metadata_json.as_ref(),
                    input.start_secs,
                    input.end_secs,
                )),
            },
        )
        .await
        .map_err(map_video_db_error)?;
        Ok(generated_video_summary(&record))
    }
}

fn trim_workflow_mode(
    source: &GeneratedVideoRecord,
    start_secs: f32,
    end_secs: f32,
) -> Result<&str, WorkerFailure> {
    validate_video_trim_range(start_secs, end_secs).map_err(WorkerFailure::invalid_request)?;
    let source_workflow_mode = source.workflow_mode.as_deref().ok_or_else(|| {
        WorkerFailure::invalid_request(format!(
            "源视频 #{} 缺少 workflow_mode，无法按生成模式保存裁剪结果",
            source.id
        ))
    })?;
    if !is_generated_video_workflow_mode(source_workflow_mode) {
        return Err(WorkerFailure::invalid_request(format!(
            "源视频 #{} workflow_mode 无效：{}",
            source.id, source_workflow_mode
        )));
    }
    if !source.duration_secs.is_finite() || source.duration_secs <= 0.0 {
        return Err(WorkerFailure::invalid_request(format!(
            "源视频 #{} 时长无效：{}",
            source.id, source.duration_secs
        )));
    }
    if end_secs > source.duration_secs {
        return Err(WorkerFailure::invalid_request("裁剪结束时间超过视频时长"));
    }
    if source.width <= 0 || source.height <= 0 {
        return Err(WorkerFailure::invalid_request(format!(
            "源视频尺寸无效：{}x{}",
            source.width, source.height
        )));
    }
    if source.fps <= 0 {
        return Err(WorkerFailure::invalid_request(format!(
            "源视频帧率无效：{}",
            source.fps
        )));
    }
    match source.chapter_id {
        None if is_canvas_video_record_fields(None, Some(source_workflow_mode)) => {
            Ok(WORKFLOW_MODE_CANVAS_TRIM)
        }
        None => Err(WorkerFailure::invalid_request(format!(
            "项目级源视频 workflow_mode 无效：{source_workflow_mode}"
        ))),
        Some(_) if !is_assembly_video_workflow_mode(source_workflow_mode) => {
            Err(WorkerFailure::invalid_request(format!(
                "章节源视频不能使用 Canvas workflow_mode：{source_workflow_mode}"
            )))
        }
        Some(_) => Ok(source_workflow_mode),
    }
}
