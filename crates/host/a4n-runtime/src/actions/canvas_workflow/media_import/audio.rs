use std::{
    fs::File,
    io::{Read, Write},
    path::PathBuf,
};

use a4n_canvas_contract::media_node::{
    CANVAS_AUDIO_STAGING_PREFIX, CanvasImportedMediaRecord, CanvasMediaRegistrationError,
    PreparedCanvasAudio, RegisterCanvasImportedMediaInput,
};
use a4n_domain::media::{MEDIA_KIND_AUDIO, audio_media_type_from_path};
use a4n_media::{MAX_IMPORT_AUDIO_BYTES, decode_uploaded_audio_data};

use super::super::{ImportCanvasMediaInput, ImportedCanvasMedia};
use crate::{
    AppState,
    actions::{app_error_message, audio_import::stage_project_audio},
};

pub(super) async fn import_canvas_audio(
    state: &AppState,
    user_id: i64,
    input: ImportCanvasMediaInput,
) -> Result<ImportedCanvasMedia, String> {
    state
        .canvas_media_import_authorization()
        .authorize_import(user_id, input.project_id)
        .await
        .map_err(app_error_message)?;
    let CanvasAudioImportSource {
        file_name,
        extension,
        mime_type,
        data,
    } = CanvasAudioImportSource::from_input(&input)?;
    let staged = stage_project_audio(
        state,
        input.project_id,
        CANVAS_AUDIO_STAGING_PREFIX,
        extension,
        move |file| data.write_to(file),
    )
    .await?;
    let result = state
        .canvas_node_worker()
        .register_imported_media(
            user_id,
            RegisterCanvasImportedMediaInput {
                project_id: input.project_id,
                record: CanvasImportedMediaRecord::Audio(PreparedCanvasAudio {
                    staging_path: staged.relative_path.clone(),
                    file_name,
                    mime_type: mime_type.to_owned(),
                    duration_secs: staged.duration_secs,
                }),
            },
        )
        .await
        .map_err(|error| match error {
            CanvasMediaRegistrationError::Rejected(error)
            | CanvasMediaRegistrationError::OutcomeUnknown(error) => app_error_message(error),
        });
    let asset = staged.finish(result)?;
    Ok(ImportedCanvasMedia {
        media_kind: MEDIA_KIND_AUDIO.into(),
        image: None,
        video: None,
        asset,
    })
}

enum CanvasAudioSourceData {
    Path(PathBuf),
    Bytes(Vec<u8>),
}

struct CanvasAudioImportSource {
    file_name: String,
    extension: &'static str,
    mime_type: &'static str,
    data: CanvasAudioSourceData,
}

impl CanvasAudioImportSource {
    fn from_input(input: &ImportCanvasMediaInput) -> Result<Self, String> {
        match (input.file_path.as_deref(), input.data_base64.as_deref()) {
            (Some(_), Some(_)) => {
                Err("导入画布音频只能提供 file_path 或 data_base64，不能同时提供".to_string())
            }
            (None, Some(data_base64)) => Self::from_upload(
                input
                    .file_name
                    .as_deref()
                    .ok_or_else(|| "导入画布音频缺少 file_name".to_string())?,
                input
                    .mime_type
                    .as_deref()
                    .ok_or_else(|| "导入画布音频缺少 mime_type".to_string())?,
                data_base64,
            ),
            (Some(_), None) if input.file_name.is_some() || input.mime_type.is_some() => {
                Err("file_path 画布音频导入不能同时提供 file_name 或 mime_type".to_string())
            }
            (Some(file_path), None) => Self::from_path(file_path),
            (None, None) => Err("导入画布音频缺少 file_path 或 data_base64".to_string()),
        }
    }

    fn from_upload(file_name: &str, mime_type: &str, data_base64: &str) -> Result<Self, String> {
        let source = decode_uploaded_audio_data(file_name, mime_type, data_base64)?;
        Ok(Self {
            file_name: source.file_name,
            extension: source.extension,
            mime_type: source.mime_type,
            data: CanvasAudioSourceData::Bytes(source.bytes),
        })
    }

    fn from_path(file_path: &str) -> Result<Self, String> {
        let trimmed = file_path.trim();
        if trimmed.is_empty() {
            return Err("请选择要导入的音频文件".to_string());
        }
        let path = PathBuf::from(trimmed);
        let metadata =
            std::fs::metadata(&path).map_err(|err| format!("无法读取导入音频文件：{err}"))?;
        if !metadata.is_file() {
            return Err("导入音频路径不是文件".to_string());
        }
        if metadata.len() > MAX_IMPORT_AUDIO_BYTES as u64 {
            return Err(format!(
                "导入画布音频不能超过 {}MB",
                MAX_IMPORT_AUDIO_BYTES / 1024 / 1024
            ));
        }
        let canonical = path
            .canonicalize()
            .map_err(|err| format!("无法解析导入音频路径：{err}"))?;
        let file_name = canonical
            .file_name()
            .and_then(|value| value.to_str())
            .map(str::to_string)
            .ok_or_else(|| "导入音频路径缺少有效文件名".to_string())?;
        let format = audio_media_type_from_path(&canonical)
            .map_err(|_| format!("导入音频格式不支持：{}", canonical.display()))?;
        Ok(Self {
            file_name,
            extension: format.extension,
            mime_type: format.mime_type,
            data: CanvasAudioSourceData::Path(canonical),
        })
    }
}

impl CanvasAudioSourceData {
    fn write_to(self, output: &mut File) -> Result<(), String> {
        match self {
            CanvasAudioSourceData::Bytes(bytes) => {
                output
                    .write_all(&bytes)
                    .map_err(|err| format!("写入画布音频文件失败：{err}"))?;
            }
            CanvasAudioSourceData::Path(path) => {
                let input =
                    File::open(path).map_err(|err| format!("打开导入画布音频文件失败：{err}"))?;
                let bytes =
                    std::io::copy(&mut input.take(MAX_IMPORT_AUDIO_BYTES as u64 + 1), output)
                        .map_err(|err| format!("复制画布音频文件失败：{err}"))?;
                if bytes > MAX_IMPORT_AUDIO_BYTES as u64 {
                    return Err("导入画布音频超出大小上限".into());
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_source_requires_mime_and_rejects_mixed_path_input() {
        let mut input = ImportCanvasMediaInput {
            project_id: 1,
            media_kind: MEDIA_KIND_AUDIO.into(),
            file_path: None,
            file_name: Some("voice.mp3".to_string()),
            mime_type: None,
            data_base64: Some("SUQz".to_string()),
        };
        assert!(CanvasAudioImportSource::from_input(&input).is_err());

        input.mime_type = Some("audio/mpeg".to_string());
        input.file_path = Some("voice.mp3".to_string());
        assert!(CanvasAudioImportSource::from_input(&input).is_err());
    }
}
