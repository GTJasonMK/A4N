use super::super::contracts::ApplyAssemblyPostprocessEditInput;
use super::super::postprocess::{
    MediaPostprocessEditInput, postprocess_edit_source, run_media_postprocess_edit,
};
use super::persistence::persist_assembly_record_output;
use crate::AppState;
use crate::actions::app_error_message;
use crate::actions::video_generation::GeneratedVideoSummary;
use crate::actions::video_generation::media::best_effort_video_thumbnail_path;
use crate::actions::video_records::{
    VideoRecordCompletionAttempt, complete_video_record, probe_video_properties,
    video_record_output_path,
};
use a4n_api_contract::video::{
    AssemblyPostprocessEditRecordInput, PrepareAssemblyPostprocessEditInput,
};
use a4n_media_contract::MediaRoot;
use a4n_storage::canonicalize_data_file_path;

pub async fn apply_assembly_postprocess_edit(
    state: &AppState,
    user_id: i64,
    push_video_id: i64,
    input: ApplyAssemblyPostprocessEditInput,
) -> Result<GeneratedVideoSummary, String> {
    let has_uploaded_source = input.source_file_name.is_some()
        || input.source_mime_type.is_some()
        || input.source_data_base64.is_some();
    let plan = state
        .video_assembly_postprocess_application()
        .prepare_assembly_postprocess_edit(
            user_id,
            PrepareAssemblyPostprocessEditInput {
                push_video_id,
                operation: input.operation,
                source_video_id: input.source_video_id,
                has_uploaded_source,
            },
        )
        .await
        .map_err(app_error_message)?;
    let chapter_id = plan.chapter_id;
    let project_id = plan.project_id;
    let base = plan.base;
    let base_path = base
        .file_path
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .ok_or_else(|| format!("后处理基底视频 #{} 没有本地文件", base.id))?;
    let base_path = canonicalize_data_file_path(
        state.data_dir(),
        base_path,
        &format!("后处理基底视频 #{}", base.id),
    )?;
    let source = postprocess_edit_source(state, plan.source, &input)?;
    let (source_root, source_duration_secs) = match source.as_ref() {
        Some(source) => {
            let root = if source.source_video_id.is_some() {
                MediaRoot::Data
            } else {
                MediaRoot::Temp
            };
            let duration_secs = probe_video_properties(state, &source.path, root, "后处理来源视频")
                .await?
                .duration_secs;
            (Some(root), Some(duration_secs))
        }
        None => (None, None),
    };
    let source_video_id = source.as_ref().and_then(|source| source.source_video_id);
    let prepared = state
        .video_assembly_postprocess_application()
        .create_assembly_postprocess_edit_record(
            user_id,
            AssemblyPostprocessEditRecordInput {
                project_id,
                push_video_id,
                expected_base_video_id: base.id,
                expected_base_updated_at: base.updated_at,
                operation: input.operation,
                at_secs: input.at_secs,
                start_secs: input.start_secs,
                end_secs: input.end_secs,
                source_video_id,
                source_file_name: source.as_ref().and_then(|source| source.file_name.clone()),
                source_duration_secs,
            },
        )
        .await
        .map_err(app_error_message)?;
    let record = prepared.video;
    let operation = input.operation;
    let start_secs = prepared.start_secs;
    let end_secs = prepared.end_secs;
    let source_path = source.as_ref().map(|source| source.path.clone());
    let (output, output_path_str, size) = persist_assembly_record_output(
        state,
        record.id,
        || {
            video_record_output_path(
                state.data_dir(),
                project_id,
                Some(chapter_id),
                record.id,
                "postprocess_edit",
                "mp4",
            )
        },
        |output| {
            let state = state.clone();
            let base_path = base_path.clone();
            let source_path = source_path.clone();
            async move {
                run_media_postprocess_edit(
                    &state,
                    MediaPostprocessEditInput {
                        base_path: &base_path,
                        source_path: source_path.as_deref(),
                        source_root,
                        output_path: &output,
                        operation,
                        start_secs,
                        end_secs,
                        base_duration_secs: base.duration_secs,
                        source_duration_secs,
                        width: base.width,
                        height: base.height,
                        fps: base.fps,
                    },
                )
                .await
            }
        },
        "后处理编辑视频文件",
        "后处理编辑视频",
        "后处理编辑视频文件",
    )
    .await?;
    let thumbnail_path =
        best_effort_video_thumbnail_path(state, project_id, chapter_id, record.id, &output).await;
    let updated = complete_video_record(
        state,
        VideoRecordCompletionAttempt {
            record_id: record.id,
            output_path: &output_path_str,
            thumbnail_path: thumbnail_path.as_deref(),
            file_size: size,
            prompt_id: None,
            metadata_json: None,
            failure_prefix: "后处理编辑视频记录完成失败",
        },
    )
    .await?;
    Ok(updated)
}
