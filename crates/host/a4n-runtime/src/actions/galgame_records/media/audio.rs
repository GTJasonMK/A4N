use std::io::Write;

use a4n_galgame_host_contract::records::{GALGAME_AUDIO_STAGING_PREFIX, PreparedGalgameAudio};
use a4n_media::decode_uploaded_audio_data;

use super::super::GalgameMediaBindingSummary;
use super::ImportGalgameAudioInput;
use crate::AppState;
use crate::actions::{app_error_message, audio_import::stage_project_audio};

pub async fn import_galgame_audio(
    state: &AppState,
    user_id: i64,
    input: ImportGalgameAudioInput,
) -> Result<GalgameMediaBindingSummary, String> {
    let worker = state.galgame_media_mutation_application();
    worker
        .check_audio_target(user_id, input.project_id, input.target_line_id)
        .await
        .map_err(app_error_message)?;
    let source =
        decode_uploaded_audio_data(&input.file_name, &input.mime_type, &input.data_base64)?;
    if !matches!(source.extension, "mp3" | "wav" | "ogg") {
        return Err(format!(
            "Galgame 音频格式不支持: {}",
            input.mime_type.trim()
        ));
    }

    let staged = stage_project_audio(
        state,
        input.project_id,
        GALGAME_AUDIO_STAGING_PREFIX,
        source.extension,
        move |file| {
            file.write_all(&source.bytes)
                .map_err(|error| format!("写入 Galgame 音频失败：{error}"))
        },
    )
    .await?;
    let result = worker
        .import_audio(
            user_id,
            input.project_id,
            PreparedGalgameAudio {
                target_line_id: input.target_line_id,
                role: input.role,
                staging_path: staged.relative_path.clone(),
                file_name: source.file_name,
                mime_type: source.mime_type.to_owned(),
                duration_secs: staged.duration_secs,
            },
        )
        .await
        .map_err(app_error_message);
    staged.finish(result)
}
