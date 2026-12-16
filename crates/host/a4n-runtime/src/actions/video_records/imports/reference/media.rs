use super::super::contracts::{ImportedVideoSource, UploadReferenceMediaVideoInput};
use super::super::source::{
    persist_imported_video_file, probe_imported_video_properties, uploaded_video_source,
};
use crate::AppState;
use crate::actions::access;
use crate::actions::video_generation::GeneratedVideoSummary;
use crate::actions::video_generation::media::best_effort_video_thumbnail_path;
use crate::actions::video_records::{
    VideoRecordCompletionAttempt, complete_video_record, video_record_output_path,
};
use a4n_video_host_contract::ImportedVideoRecordFacts;
use a4n_video_host_contract::preparation::ReferenceMediaVideoTarget;
use chrono::Utc;

pub async fn upload_reference_media_video(
    state: &AppState,
    user_id: i64,
    project_id: i64,
    chapter_id: i64,
    input: UploadReferenceMediaVideoInput,
) -> Result<GeneratedVideoSummary, String> {
    let source = uploaded_video_source(
        state.temp_dir(),
        &input.file_name,
        &input.mime_type,
        &input.data_base64,
        "导入参考媒体视频",
    )?;
    create_imported_reference_media_video(
        state,
        user_id,
        project_id,
        chapter_id,
        input.segment_plan_prompt_id,
        input.target_segment,
        source,
    )
    .await
}

async fn create_imported_reference_media_video(
    state: &AppState,
    user_id: i64,
    project_id: i64,
    chapter_id: i64,
    segment_prompt_id: i64,
    target_segment: a4n_api_contract::video::VideoSegmentTarget,
    source: ImportedVideoSource,
) -> Result<GeneratedVideoSummary, String> {
    access::verify_project_editor_string(state, user_id, project_id).await?;
    let properties = probe_imported_video_properties(state, &source, "导入参考媒体视频").await?;
    let imported_at = Utc::now().to_rfc3339();
    let video_id = state
        .video_reference_media_import_application()
        .create_imported_reference_media_video_record(
            user_id,
            ReferenceMediaVideoTarget {
                project_id,
                chapter_id,
                segment_plan_prompt_id: segment_prompt_id,
                source_shot_id: target_segment.source_shot_id.into(),
                segment_index_in_shot: target_segment.segment_index_in_shot,
            },
            ImportedVideoRecordFacts {
                properties,
                source_file_name: &source.file_name,
                source_extension: source.extension,
                imported_at: &imported_at,
            },
        )
        .await
        .map_err(crate::actions::app_error_message)?;

    let (output, output_path_str) = persist_imported_video_file(
        state,
        video_id,
        &source.path,
        || {
            video_record_output_path(
                state.data_dir(),
                project_id,
                Some(chapter_id),
                video_id,
                "reference_media_import",
                source.extension,
            )
        },
        "复制导入参考媒体视频失败",
        "导入参考媒体视频",
        "导入参考媒体视频文件",
    )
    .await?;
    let thumbnail_path =
        best_effort_video_thumbnail_path(state, project_id, chapter_id, video_id, &output).await;
    let updated = complete_video_record(
        state,
        VideoRecordCompletionAttempt {
            record_id: video_id,
            output_path: &output_path_str,
            thumbnail_path: thumbnail_path.as_deref(),
            file_size: source.file_size,
            prompt_id: None,
            metadata_json: None,
            failure_prefix: "导入参考媒体视频记录完成失败",
        },
    )
    .await?;
    Ok(updated)
}
