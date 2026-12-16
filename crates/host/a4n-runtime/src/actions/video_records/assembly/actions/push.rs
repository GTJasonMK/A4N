use super::super::cache::{
    AssemblyCacheManifestInput, build_assembly_cache_manifest, run_ffmpeg_assemble_videos,
};
use super::super::contracts::{AssemblyPushResult, PushAssembledChapterVideoInput};
use super::super::push::resolve_assembly_clips;
use super::persistence::persist_assembly_record_output;
use crate::AppState;
use crate::actions::app_error_message;
use crate::actions::video_generation::media::best_effort_video_thumbnail_path;
use crate::actions::video_records::{
    VideoRecordCompletionAttempt, complete_video_record, video_record_output_path,
};
use a4n_api_contract::video::{CreateAssemblyPushRecordInput, PreparedAssemblyPushRecord};
use a4n_domain::video_workflow::ASSEMBLY_PUSH_STATUS_PENDING;

pub async fn push_assembled_chapter_video(
    state: &AppState,
    user_id: i64,
    project_id: i64,
    chapter_id: i64,
    workflow_mode: String,
    input: PushAssembledChapterVideoInput,
) -> Result<AssemblyPushResult, String> {
    // The reservation must be settled even if the caller disconnects during rendering.
    tokio::spawn(render_push(
        state.clone(),
        user_id,
        CreateAssemblyPushRecordInput {
            project_id,
            chapter_id,
            workflow_mode,
            end_video_id: input.end_video_id,
        },
    ))
    .await
    .map_err(|error| format!("推送成片任务异常终止：{error}"))?
}

async fn render_push(
    state: AppState,
    user_id: i64,
    input: CreateAssemblyPushRecordInput,
) -> Result<AssemblyPushResult, String> {
    let project_id = input.project_id;
    let chapter_id = input.chapter_id;
    let PreparedAssemblyPushRecord {
        record_id,
        workflow_mode,
        width,
        height,
        fps,
        clips,
        push_index,
    } = state
        .video_assembly_push_application()
        .create_assembly_push_record(user_id, input)
        .await
        .map_err(app_error_message)?;
    let source_video_ids = clips.iter().map(|clip| clip.video_id).collect();
    let state = &state;
    let (output, output_path_str, size) = persist_assembly_record_output(
        state,
        record_id,
        || {
            video_record_output_path(
                state.data_dir(),
                project_id,
                Some(chapter_id),
                record_id,
                "assembly_push",
                "mp4",
            )
        },
        |output| async move {
            let clips = resolve_assembly_clips(state.data_dir(), clips)?;
            let manifest = build_assembly_cache_manifest(
                state,
                AssemblyCacheManifestInput {
                    project_id,
                    chapter_id,
                    workflow_mode: &workflow_mode,
                    width,
                    height,
                    fps,
                    clips: &clips,
                },
            )
            .await?;
            run_ffmpeg_assemble_videos(state, &clips, &output, width, height, fps, &manifest).await
        },
        "推送成片文件",
        "推送成片",
        "推送成片文件",
    )
    .await?;
    let thumbnail_path =
        best_effort_video_thumbnail_path(state, project_id, chapter_id, record_id, &output).await;
    let updated = complete_video_record(
        state,
        VideoRecordCompletionAttempt {
            record_id,
            output_path: &output_path_str,
            thumbnail_path: thumbnail_path.as_deref(),
            file_size: size,
            prompt_id: None,
            metadata_json: None,
            failure_prefix: "推送成片记录完成失败",
        },
    )
    .await?;
    Ok(AssemblyPushResult {
        video: updated,
        source_video_ids,
        push_index,
        status: ASSEMBLY_PUSH_STATUS_PENDING.to_string(),
    })
}
