use crate::AppState;
use crate::actions::video_records::assembly::{
    AssemblyCacheManifestInput, build_assembly_cache_manifest, resolve_assembly_clips,
    run_ffmpeg_assemble_videos,
};
use crate::actions::video_records::{
    VideoRecordCompletionAttempt, complete_video_record, video_record_output_path,
};
use a4n_canvas_contract::media_node::{BeginCanvasAssemblyInput, CanvasAssemblyPlan};
use a4n_domain::video_workflow::WORKFLOW_MODE_CANVAS_ASSEMBLY;
use a4n_error::append_secondary_message;
use a4n_storage::{data_file_record_facts, remove_created_file_on_error};

pub(crate) async fn assemble_canvas_videos(
    state: &AppState,
    user_id: i64,
    project_id: i64,
    video_ids: Vec<i64>,
    title: Option<String>,
) -> Result<i64, String> {
    let plan = state
        .canvas_media_record_application()
        .begin_video_assembly(
            user_id,
            BeginCanvasAssemblyInput {
                project_id,
                video_ids,
                title,
            },
        )
        .await
        .map_err(crate::actions::app_error_message)?;
    let record_id = plan.record_id;
    let (output_path_str, file_size) = match render_canvas_assembly(state, project_id, plan).await {
        Ok(facts) => facts,
        Err(error) => {
            let mark_failed_error = state
                .video_record_failure_application()
                .mark_error_status_and_prompt(record_id, None, "failed", &error)
                .await
                .map_err(crate::actions::app_error_message)
                .err();
            return Err(append_secondary_message(error, mark_failed_error));
        }
    };
    complete_video_record(
        state,
        VideoRecordCompletionAttempt {
            record_id,
            output_path: &output_path_str,
            thumbnail_path: None,
            file_size,
            prompt_id: None,
            metadata_json: None,
            failure_prefix: "更新画布成片记录失败",
        },
    )
    .await
    .map(|video| video.id)
}

async fn render_canvas_assembly(
    state: &AppState,
    project_id: i64,
    plan: CanvasAssemblyPlan,
) -> Result<(String, i64), String> {
    let CanvasAssemblyPlan {
        record_id,
        clips,
        width,
        height,
        fps,
    } = plan;
    let clips = resolve_assembly_clips(state.data_dir(), clips)?;
    let manifest = build_assembly_cache_manifest(
        state,
        AssemblyCacheManifestInput {
            project_id,
            chapter_id: 0,
            workflow_mode: WORKFLOW_MODE_CANVAS_ASSEMBLY,
            width,
            height,
            fps,
            clips: &clips,
        },
    )
    .await?;
    let output = video_record_output_path(
        state.data_dir(),
        project_id,
        None,
        record_id,
        WORKFLOW_MODE_CANVAS_ASSEMBLY,
        "mp4",
    )?;
    remove_created_file_on_error(&output, "画布成片文件", async {
        run_ffmpeg_assemble_videos(state, &clips, &output, width, height, fps, &manifest).await?;
        data_file_record_facts(state.data_dir(), &output, "画布成片", "画布成片文件")
    })
    .await
}
