use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use sha2::{Digest, Sha256};

fn loader_path_variable() -> &'static str {
    if cfg!(windows) {
        "PATH"
    } else if cfg!(target_os = "macos") {
        "DYLD_LIBRARY_PATH"
    } else {
        "LD_LIBRARY_PATH"
    }
}

pub fn component_runtime_dirs(executable: &Path) -> Vec<PathBuf> {
    let Some(binary_dir) = executable.parent() else {
        return Vec::new();
    };
    let mut directories = vec![binary_dir.join("services"), binary_dir.join("bin/services")];
    if binary_dir.file_name() == Some(OsStr::new("MacOS"))
        && let Some(contents_dir) = binary_dir.parent()
        && contents_dir.file_name() == Some(OsStr::new("Contents"))
    {
        directories.insert(0, contents_dir.join("Resources"));
    } else {
        directories.push(binary_dir.join("resources"));
    }
    if cfg!(windows) {
        directories.insert(0, binary_dir.to_path_buf());
    }
    directories
}

fn runtime_search_paths(component: Option<&Path>) -> io::Result<Vec<PathBuf>> {
    let host = std::env::current_exe()?;
    let mut paths = component.map(component_runtime_dirs).unwrap_or_default();
    paths.extend(component_runtime_dirs(&host));
    if let Some(inherited) = std::env::var_os(loader_path_variable()) {
        paths.extend(std::env::split_paths(&inherited));
    }
    Ok(paths)
}

pub fn configure_component_library_path(
    command: &mut Command,
    executable: &Path,
) -> io::Result<()> {
    let key = loader_path_variable();
    let configured = command
        .get_envs()
        .find(|(name, _)| *name == OsStr::new(key))
        .and_then(|(_, value)| value);
    command.env(key, component_library_path(executable, configured)?);
    Ok(())
}

pub fn component_library_path(
    executable: &Path,
    configured: Option<&OsStr>,
) -> io::Result<OsString> {
    let mut paths = runtime_search_paths(Some(executable))?;
    if let Some(configured) = configured {
        paths.extend(std::env::split_paths(configured));
    }
    let mut unique = Vec::new();
    for path in paths {
        if !unique.contains(&path) {
            unique.push(path);
        }
    }
    std::env::join_paths(unique).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
}

pub(crate) fn core_library_name(name: &str) -> bool {
    #[cfg(windows)]
    let lowercase = name.to_ascii_lowercase();
    #[cfg(windows)]
    let name = lowercase.as_str();
    if matches!(name, "a4n_db.dll" | "liba4n_db.so" | "liba4n_db.dylib") {
        return true;
    }
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return false;
    };
    let hash = stem
        .strip_prefix("libstd-")
        .or_else(|| stem.strip_prefix("std-"));
    matches!(extension, "dll" | "so" | "dylib")
        && hash.is_some_and(|value| {
            !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

pub(crate) fn validate_core_library_requirements(
    requirements: &BTreeMap<String, String>,
) -> Result<(), String> {
    if requirements.iter().any(|(name, digest)| {
        !core_library_name(name)
            || digest.len() != 64
            || !digest.bytes().all(|byte| byte.is_ascii_hexdigit())
    }) {
        return Err("功能包共享 Rust 运行库清单无效".into());
    }
    Ok(())
}

pub(crate) fn verify_core_libraries(
    requirements: &BTreeMap<String, String>,
    component: Option<&Path>,
) -> Result<(), String> {
    if requirements.is_empty() {
        return Ok(());
    }
    let directories = runtime_search_paths(component).map_err(|error| error.to_string())?;
    verify_libraries_at(requirements, &directories)
}

fn verify_libraries_at(
    requirements: &BTreeMap<String, String>,
    directories: &[PathBuf],
) -> Result<(), String> {
    for (name, expected) in requirements {
        let path = directories
            .iter()
            .map(|directory| directory.join(name))
            .find(|path| path.is_file())
            .ok_or_else(|| format!("Core 缺少功能包需要的共享 Rust 运行库 {name}"))?;
        verify_file_sha256(&path, expected)
            .map_err(|error| format!("功能包与 Core 共享 Rust 运行库不配套: {name}: {error}"))?;
    }
    Ok(())
}

pub(crate) fn verify_file_sha256(path: &Path, expected: &str) -> Result<(), String> {
    let mut input = fs::File::open(path).map_err(|error| error.to_string())?;
    let mut digest = Sha256::new();
    io::copy(&mut input, &mut digest).map_err(|error| error.to_string())?;
    if !format!("{:x}", digest.finalize()).eq_ignore_ascii_case(expected) {
        return Err("文件 SHA-256 不匹配".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_resources_and_portable_libraries_follow_the_executable() {
        let portable = component_runtime_dirs(Path::new("/app/bin/worker"));
        assert!(portable.contains(&PathBuf::from("/app/bin/services")));
        assert_eq!(
            component_runtime_dirs(Path::new("/A4N.app/Contents/MacOS/worker"))[0],
            Path::new("/A4N.app/Contents/Resources")
        );
    }

    #[test]
    fn runtime_verification_rejects_the_first_incompatible_copy() {
        let core = tempfile::tempdir().unwrap();
        let shadow = tempfile::tempdir().unwrap();
        let name = "liba4n_db.so";
        fs::write(core.path().join(name), b"linked runtime").unwrap();
        fs::write(shadow.path().join(name), b"incompatible runtime").unwrap();
        let requirements = BTreeMap::from([(
            name.into(),
            format!("{:x}", Sha256::digest(b"linked runtime")),
        )]);
        let core = core.path().to_path_buf();
        let shadow = shadow.path().to_path_buf();
        verify_libraries_at(&requirements, std::slice::from_ref(&core)).unwrap();
        let error = verify_libraries_at(&requirements, &[shadow, core]).unwrap_err();
        assert!(error.contains("不配套") && error.contains(name), "{error}");
        assert!(
            verify_libraries_at(&requirements, &[])
                .unwrap_err()
                .contains("缺少")
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn actual_child_receives_package_and_inherited_library_paths_without_changing_parent() {
        let parent = std::env::var_os("LD_LIBRARY_PATH");
        let mut command = Command::new("sh");
        command
            .args(["-c", "printf '%s' \"$LD_LIBRARY_PATH\""])
            .env("LD_LIBRARY_PATH", "/parent runtime:/app/bin/services");
        configure_component_library_path(&mut command, Path::new("/app/bin/worker")).unwrap();
        let output = command.output().unwrap();
        assert!(output.status.success());
        let value = String::from_utf8(output.stdout).unwrap();
        let paths = std::env::split_paths(OsStr::new(&value)).collect::<Vec<_>>();
        assert_eq!(paths[0], Path::new("/app/bin/services"));
        assert!(paths.contains(&PathBuf::from("/parent runtime")));
        assert_eq!(
            paths
                .iter()
                .filter(|path| **path == Path::new("/app/bin/services"))
                .count(),
            1
        );
        assert_eq!(std::env::var_os("LD_LIBRARY_PATH"), parent);
    }
}
