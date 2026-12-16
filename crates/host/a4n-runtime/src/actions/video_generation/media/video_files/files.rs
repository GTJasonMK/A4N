use super::paths::ensure_chapter_videos_dir;
use a4n_canvas_contract::media_node::canvas_video_staging_prefix;
use a4n_domain::media::canonical_video_extension;
use a4n_storage::{
    ProjectPaths, data_dir_relative_path, deletable_data_dir_path,
    remove_created_file_on_error_sync,
};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

pub(crate) fn save_video_bytes(
    data_dir: &Path,
    project_id: i64,
    chapter_id: i64,
    video_id: i64,
    bytes: &[u8],
    format: &str,
) -> Result<PathBuf, String> {
    let dir = ensure_chapter_videos_dir(data_dir, project_id, chapter_id)?;
    let extension = required_video_file_extension(format)?;
    let path = dir.join(format!("video_{video_id}.{extension}"));
    remove_created_file_on_error_sync(&path, "视频文件", || {
        std::fs::write(&path, bytes).map_err(|e| format!("无法写入视频：{e}"))
    })?;
    Ok(path)
}

pub(crate) fn required_video_file_extension(format: &str) -> Result<&'static str, String> {
    let format = format.trim();
    if format.is_empty() {
        return Err("视频 provider 未返回文件格式，无法保存视频".to_string());
    }
    canonical_video_extension(format)
        .ok_or_else(|| format!("视频 provider 返回了不支持的文件格式：{format}"))
}

pub(crate) fn canvas_video_file_paths(
    data_dir: &Path,
    project_id: i64,
    video_id: i64,
    format: &str,
) -> Result<(String, String), String> {
    let extension = required_video_file_extension(format)?;
    let dir = ProjectPaths::new(data_dir, project_id).videos_dir();
    deletable_data_dir_path(data_dir, &dir, "项目视频目录")?;
    std::fs::create_dir_all(&dir).map_err(|error| format!("无法创建项目视频目录：{error}"))?;
    let name = format!(
        "{}{}.{extension}",
        canvas_video_staging_prefix(video_id),
        uuid::Uuid::new_v4().simple(),
    );
    let staging = data_dir_relative_path(data_dir, &dir.join(&name), "画布暂存视频")?;
    let output = data_dir_relative_path(
        data_dir,
        &dir.join(name.trim_start_matches('.')),
        "画布视频",
    )?;
    Ok((staging, output))
}

pub(crate) fn remove_partial_video_file(path: &Path, label: &str) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("{label}删除失败：{err}")),
    }
}
