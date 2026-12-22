use super::cache::{AssemblyCacheManifestInput, build_assembly_cache_manifest};
use super::contracts::{AssemblyClip, AssemblyRequestContext};
use crate::AppState;
use crate::actions::app_error_message;
use a4n_api_contract::video::{AssemblyClipRecord, AssemblyRecordsInput};
use std::path::Path;

pub(super) async fn assembly_request_context(
    state: &AppState,
    user_id: i64,
    project_id: i64,
    chapter_id: i64,
    workflow_mode: String,
    action: &str,
) -> Result<Option<AssemblyRequestContext>, String> {
    let Some(prepared) = state
        .video_assembly_planning_application()
        .assembly_records(
            user_id,
            AssemblyRecordsInput {
                project_id,
                chapter_id,
                workflow_mode,
                operation: action.to_string(),
            },
        )
        .await
        .map_err(app_error_message)?
    else {
        return Ok(None);
    };
    let clips = resolve_assembly_clips(state.data_dir(), prepared.clips)?;
    let chapter_videos_dir = crate::actions::video_generation::media::ensure_chapter_videos_dir(
        state.data_dir(),
        project_id,
        chapter_id,
    )?;
    let output_path = chapter_videos_dir.join(format!("assembled_{}.mp4", prepared.workflow_mode));
    let manifest_path = output_path.with_extension("mp4.cache.json");
    let manifest = build_assembly_cache_manifest(
        state,
        AssemblyCacheManifestInput {
            project_id,
            chapter_id,
            workflow_mode: &prepared.workflow_mode,
            width: prepared.width,
            height: prepared.height,
            fps: prepared.fps,
            clips: &clips,
        },
    )
    .await?;
    Ok(Some(AssemblyRequestContext {
        clips,
        duration_secs: prepared.duration_secs,
        output_path,
        manifest_path,
        manifest,
    }))
}

pub(in crate::actions::video_records) fn resolve_assembly_clips(
    data_dir: &Path,
    records: Vec<AssemblyClipRecord>,
) -> Result<Vec<AssemblyClip>, String> {
    records
        .into_iter()
        .map(|record| {
            let path = a4n_storage::canonicalize_data_file_path(
                data_dir,
                &record.file_path,
                &format!("成片片段视频 #{}", record.video_id),
            )?;
            Ok(AssemblyClip { record, path })
        })
        .collect()
}
