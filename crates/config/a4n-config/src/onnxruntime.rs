use std::path::{Path, PathBuf};

use a4n_error::AppError;

pub fn library_name() -> &'static str {
    if cfg!(windows) {
        "onnxruntime.dll"
    } else if cfg!(target_os = "macos") {
        "libonnxruntime.dylib"
    } else {
        "libonnxruntime.so.1"
    }
}

pub fn loader_path_variable() -> &'static str {
    if cfg!(windows) {
        "PATH"
    } else if cfg!(target_os = "macos") {
        "DYLD_LIBRARY_PATH"
    } else {
        "LD_LIBRARY_PATH"
    }
}

/// Resolve only when the caller owns local embedding execution or its build.
pub fn library_dir(bundled_dirs: &[PathBuf]) -> Result<PathBuf, AppError> {
    let configured = crate::optional_non_empty_env_path("A4N_ONNXRUNTIME_ROOT")?;
    resolve_library_dir(bundled_dirs, configured.as_deref())
}

fn resolve_library_dir(
    bundled_dirs: &[PathBuf],
    configured: Option<&Path>,
) -> Result<PathBuf, AppError> {
    if let Some(root) = configured {
        return library_in_root(root);
    }
    if let Some(directory) = bundled_dirs
        .iter()
        .find(|directory| directory.join(library_name()).is_file())
    {
        return Ok(directory.clone());
    }
    let data_home = match crate::optional_non_empty_env_path("XDG_DATA_HOME")? {
        Some(path) => path,
        None => crate::optional_non_empty_env_path("HOME")?
            .map(|path| path.join(".local/share"))
            .ok_or_else(|| AppError::ConfigError("无法确定 ONNX Runtime 目录".into()))?,
    };
    let version = include_str!("../../../../tools/onnxruntime/VERSION").trim();
    let root = data_home.join("a4n/onnxruntime").join(version);
    let installed_version = std::fs::read_to_string(root.join("VERSION_NUMBER"))
        .map_err(|error| AppError::ConfigError(format!("读取 ONNX Runtime 版本失败: {error}")))?;
    if installed_version.trim() != version {
        return Err(AppError::ConfigError(format!(
            "ONNX Runtime 版本不匹配，需要 {version}: {}",
            root.display()
        )));
    }
    library_in_root(&root)
}

fn library_in_root(root: &Path) -> Result<PathBuf, AppError> {
    [root.join("lib"), root.to_path_buf()]
        .into_iter()
        .find(|directory| directory.join(library_name()).is_file())
        .ok_or_else(|| {
            AppError::ConfigError(format!(
                "缺少 ONNX Runtime {}: {}",
                library_name(),
                root.display()
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_roots_require_the_library_in_root_or_lib() {
        let directory = tempfile::tempdir().unwrap();
        assert!(library_in_root(directory.path()).is_err());
        std::fs::write(directory.path().join(library_name()), b"runtime").unwrap();
        assert_eq!(library_in_root(directory.path()).unwrap(), directory.path());
        let lib = directory.path().join("lib");
        std::fs::create_dir(&lib).unwrap();
        std::fs::write(lib.join(library_name()), b"runtime").unwrap();
        assert_eq!(library_in_root(directory.path()).unwrap(), lib);
    }

    #[test]
    fn installed_bundle_is_used_and_invalid_explicit_root_is_not_hidden() {
        let directory = tempfile::tempdir().unwrap();
        let bundled = directory.path().join("bin/services");
        std::fs::create_dir_all(&bundled).unwrap();
        std::fs::write(bundled.join(library_name()), b"runtime").unwrap();
        assert_eq!(
            resolve_library_dir(&[bundled.clone()], None).unwrap(),
            bundled
        );
        assert!(resolve_library_dir(&[bundled], Some(&directory.path().join("missing"))).is_err());
    }
}
