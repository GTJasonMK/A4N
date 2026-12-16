use std::{
    fs::File,
    io::{ErrorKind, Write},
};

use a4n_api_contract::media::MediaAudioProbeHostPort;
use a4n_error::append_secondary_message;
use a4n_storage::{ProjectPaths, data_dir_relative_file_path, deletable_data_dir_path};
use tempfile::TempPath;

use crate::AppState;

pub(super) struct StagedProjectAudio {
    file: TempPath,
    pub relative_path: String,
    pub duration_secs: f32,
}

impl StagedProjectAudio {
    pub fn finish<T>(self, result: Result<T, String>) -> Result<T, String> {
        close_staged_audio(self.file, result)
    }
}

pub(super) async fn stage_project_audio(
    state: &AppState,
    project_id: i64,
    prefix: &str,
    extension: &str,
    write: impl FnOnce(&mut File) -> Result<(), String> + Send,
) -> Result<StagedProjectAudio, String> {
    let data_dir = state.data_dir();
    let root = data_dir
        .canonicalize()
        .map_err(|error| format!("无法读取项目数据目录：{error}"))?;
    let directory = ProjectPaths::new(&root, project_id).audio_dir();
    deletable_data_dir_path(&root, &directory, "项目音频目录")?;
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("无法创建项目音频目录：{error}"))?;
    let mut file = tempfile::Builder::new()
        .prefix(prefix)
        .suffix(&format!(".{extension}"))
        .rand_bytes(16)
        .tempfile_in(directory)
        .map_err(|error| format!("暂存音频失败：{error}"))?;
    let written = write(file.as_file_mut()).and_then(|()| {
        file.flush()
            .map_err(|error| format!("刷新音频失败：{error}"))
    });
    let staged = file.into_temp_path();
    let result = async {
        written?;
        let relative_path = data_dir_relative_file_path(data_dir, &staged, "暂存音频")?;
        let duration_secs = state
            .probe_audio_duration_secs(&relative_path)
            .await
            .map_err(super::app_error_message)?;
        Ok((relative_path, duration_secs))
    }
    .await;
    match result {
        Ok((relative_path, duration_secs)) => Ok(StagedProjectAudio {
            file: staged,
            relative_path,
            duration_secs,
        }),
        Err(error) => close_staged_audio(staged, Err(error)),
    }
}

fn close_staged_audio<T>(staged: TempPath, result: Result<T, String>) -> Result<T, String> {
    // Publication moves the file out of the Host's staging name.
    match staged.close() {
        Ok(()) => result,
        Err(error) if error.kind() == ErrorKind::NotFound => result,
        Err(error) => {
            let cleanup = format!("清理暂存音频失败：{error}");
            Err(match result {
                Ok(_) => cleanup,
                Err(primary) => append_secondary_message(primary, Some(cleanup)),
            })
        }
    }
}
