use std::{
    fs::File,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

use super::{
    deletable_data_file_path,
    paths::{
        canonicalize_data_file_path, canonicalize_path_in_data_dir, data_dir_relative_file_path,
        data_dir_relative_path,
    },
    remove_created_file_on_error_sync,
};

pub fn staged_media_destination(
    data_dir: &Path,
    directory: &Path,
    staging_path: &str,
    staging_prefix: &str,
    extension: &str,
) -> Result<String, String> {
    let staged = canonicalize_data_file_path(data_dir, staging_path, "项目暂存媒体")?;
    let directory = canonicalize_path_in_data_dir(data_dir, directory, "项目媒体目录")
        .map_err(|error| error.to_string())?;
    let final_name = staged
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| name.starts_with(staging_prefix))
        .and_then(|name| name.strip_prefix('.'))
        .ok_or_else(|| "项目暂存媒体名称无效".to_string())?;
    if staged.parent() != Some(directory.as_path())
        || staged.extension().and_then(|value| value.to_str()) != Some(extension)
    {
        return Err("项目暂存媒体路径无效".into());
    }
    let relative =
        data_dir_relative_path(data_dir, &staged.with_file_name(final_name), "项目媒体")?;
    if deletable_data_file_path(data_dir, &relative, "项目媒体")?.is_some() {
        return Err("项目媒体最终文件已存在".into());
    }
    Ok(relative)
}

pub fn persist_created_media_file<R>(
    data_dir: &Path,
    output: &Path,
    create_file: R,
    file_label: &str,
    relative_path_label: &str,
    metadata_label: &str,
) -> Result<(String, i64), String>
where
    R: FnOnce(&Path) -> Result<(), String>,
{
    remove_created_file_on_error_sync(output, file_label, || {
        create_file(output)?;
        data_file_record_facts(data_dir, output, relative_path_label, metadata_label)
    })
}

pub fn data_file_record_facts(
    data_dir: &Path,
    path: &Path,
    relative_path_label: &str,
    metadata_label: &str,
) -> Result<(String, i64), String> {
    let metadata = std::fs::metadata(path)
        .map_err(|error| format!("无法读取{metadata_label}元数据：{error}"))?;
    if !metadata.is_file() {
        return Err(format!("{metadata_label}不是文件"));
    }
    let file_size = i64::try_from(metadata.len())
        .map_err(|_| format!("{metadata_label}过大，无法记录文件大小"))?;
    let relative_path = data_dir_relative_file_path(data_dir, path, relative_path_label)?;
    Ok((relative_path, file_size))
}

/// Reads the durable facts used by publication recovery and cleanup fencing.
pub fn inspect_data_file_facts(
    data_dir: &Path,
    relative_path: &str,
    label: &str,
) -> Result<Option<(PathBuf, i64, String)>, String> {
    let Some(path) = deletable_data_file_path(data_dir, relative_path, label)? else {
        return Ok(None);
    };
    let mut hash = Sha256::new();
    let read = File::open(&path)
        .and_then(|mut file| std::io::copy(&mut file, &mut hash))
        .map_err(|error| format!("读取{}失败：{error}", path.display()))?;
    let file_size = i64::try_from(read).map_err(|_| format!("{label}过大，无法记录文件大小"))?;
    Ok(Some((path, file_size, format!("{:x}", hash.finalize()))))
}

/// Promotes a staged file without weakening the data-directory boundary.
/// Publication rows remain the crash-recovery source of truth if the process
/// stops after rename and before the database commit.
pub fn promote_data_file(
    data_dir: &Path,
    staging_path: &str,
    final_path: &str,
    label: &str,
) -> Result<(), String> {
    let source = deletable_data_file_path(data_dir, staging_path, label)?
        .ok_or_else(|| format!("{label}暂存文件不存在"))?;
    if deletable_data_file_path(data_dir, final_path, label)?.is_some() {
        return Err(format!("{label}最终文件已存在"));
    }
    let canonical_data_dir = data_dir
        .canonicalize()
        .map_err(|error| format!("无法解析数据目录：{error}"))?;
    let target = canonical_data_dir.join(Path::new(final_path.trim()));
    File::options()
        .write(true)
        .open(&source)
        .and_then(|file| file.sync_all())
        .map_err(|error| format!("{label}提升前同步失败：{error}"))?;
    std::fs::rename(&source, &target).map_err(|error| format!("{label}原子提升失败：{error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn staged_audio_destination_is_scoped_and_unoccupied() {
        let root = std::env::temp_dir().join(format!(
            "a4n_staged_audio_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = "projects/7/audio/.canvas_audio_fixture.wav";
        let final_path = "projects/7/audio/canvas_audio_fixture.wav";
        std::fs::create_dir_all(root.join("projects/7/audio")).unwrap();
        std::fs::create_dir_all(root.join("projects/8/audio")).unwrap();
        std::fs::write(root.join(path), b"wave").unwrap();
        assert_eq!(
            staged_media_destination(
                &root,
                &root.join("projects/7/audio"),
                path,
                ".canvas_audio_",
                "wav"
            )
            .unwrap(),
            final_path
        );
        assert!(
            staged_media_destination(
                &root,
                &root.join("projects/8/audio"),
                path,
                ".canvas_audio_",
                "wav"
            )
            .is_err()
        );
        assert!(
            staged_media_destination(
                &root,
                &root.join("projects/7/audio"),
                path,
                ".canvas_audio_",
                "mp3"
            )
            .is_err()
        );
        std::fs::write(root.join(final_path), b"existing").unwrap();
        assert!(
            staged_media_destination(
                &root,
                &root.join("projects/7/audio"),
                path,
                ".canvas_audio_",
                "wav"
            )
            .is_err()
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
