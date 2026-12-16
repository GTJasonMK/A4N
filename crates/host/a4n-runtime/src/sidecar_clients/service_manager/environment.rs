use std::collections::HashMap;
use std::path::{Path, PathBuf};

use a4n_config::app_config::AppConfig;
use a4n_config::{optional_non_empty_env_path, optional_non_empty_env_string};
use a4n_process_catalog::{component_library_path, component_runtime_dirs};
use a4n_service_protocol::{EMBEDDING_CACHE_DIR_ENV, PROMPT_SERVICE_PROMPTS_DIR_ENV};

pub(super) fn apply_common_sidecar_env(
    env: &mut HashMap<String, String>,
    config: &AppConfig,
    service: &str,
    executable: &Path,
) -> Result<(), String> {
    env.insert("A4N_DATA_DIR".to_string(), path_string(&config.data_dir)?);
    env.insert("A4N_CACHE_DIR".to_string(), path_string(&config.cache_dir)?);
    env.insert("A4N_TEMP_DIR".to_string(), path_string(&config.temp_dir)?);
    env.insert("A4N_LOG_DIR".to_string(), path_string(&config.log_dir)?);
    if service == a4n_service_protocol::RAG_SERVICE_NAME {
        let rag_data_dir = configured_path("A4N_RAG_SERVICE_DATA_DIR", &config.data_dir)?;
        env.insert(
            "A4N_RAG_SERVICE_DATA_DIR".to_string(),
            path_string(&rag_data_dir)?,
        );
        for key in ["A4N_QDRANT_URL", "A4N_QDRANT_COLLECTION"] {
            if let Some(value) =
                optional_non_empty_env_string(key).map_err(|error| error.to_string())?
            {
                env.insert(key.to_string(), value);
            }
        }
    }
    if service == a4n_service_protocol::EMBEDDING_LOCAL_SERVICE_NAME {
        let embedding_cache_dir =
            configured_path(EMBEDDING_CACHE_DIR_ENV, &config.embedding_models_dir())?;
        env.insert(
            EMBEDDING_CACHE_DIR_ENV.to_string(),
            path_string(&embedding_cache_dir)?,
        );
        if let Some(endpoint) =
            optional_non_empty_env_string("HF_ENDPOINT").map_err(|error| error.to_string())?
        {
            env.insert("HF_ENDPOINT".to_string(), endpoint);
        }
    }
    if service == a4n_service_protocol::PROMPT_SERVICE_NAME {
        apply_prompt_resources_env(env, config)?;
    }
    for key in [
        "PATH",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "NO_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
        "no_proxy",
        "RUST_LOG",
    ] {
        if let Some(value) =
            optional_non_empty_env_string(key).map_err(|error| error.to_string())?
        {
            env.insert(key.to_string(), value);
        }
    }
    let variable = a4n_config::onnxruntime::loader_path_variable();
    let paths = component_library_path(executable, None)
        .map_err(|error| format!("构造 {variable} 失败: {error}"))?;
    env.insert(variable.into(), paths.to_string_lossy().into_owned());
    Ok(())
}

fn apply_prompt_resources_env(
    env: &mut HashMap<String, String>,
    config: &AppConfig,
) -> Result<(), String> {
    let prompts_dir = crate::prompt_resources::bundled_prompts_dir(&config.data_dir)?;
    env.insert(
        PROMPT_SERVICE_PROMPTS_DIR_ENV.to_string(),
        path_string(&prompts_dir)?,
    );
    Ok(())
}

pub(super) fn apply_embedding_runtime_env(
    env: &mut HashMap<String, String>,
    executable: &Path,
    config: &AppConfig,
) -> Result<(), String> {
    let mut bundled_dirs = component_runtime_dirs(executable);
    if let Some(parent) = executable.parent() {
        bundled_dirs.push(parent.to_path_buf());
    }
    let spec = a4n_process_catalog::service_catalog_entry_ref(
        a4n_service_protocol::EMBEDDING_LOCAL_SERVICE_NAME,
    )
    .ok_or("embedding-local Service 不在进程 catalog 中")?;
    let installed = a4n_process_catalog::PackageStore::new(&config.data_dir)
        .resolve_runtime_file(&spec.launcher, a4n_config::onnxruntime::library_name())?;
    let library_dir = match installed {
        Some(path) => path
            .parent()
            .ok_or("ONNX Runtime 缺少父目录")?
            .to_path_buf(),
        None => a4n_config::onnxruntime::library_dir(&bundled_dirs)
            .map_err(|error| error.to_string())?,
    };
    let variable = a4n_config::onnxruntime::loader_path_variable();
    let mut paths = vec![library_dir.clone()];
    if let Some(current) = env.get(variable) {
        paths.extend(std::env::split_paths(std::ffi::OsStr::new(current)));
    }
    env.insert(
        variable.into(),
        std::env::join_paths(paths)
            .map_err(|error| format!("构造 {variable} 失败: {error}"))?
            .to_string_lossy()
            .into_owned(),
    );
    Ok(())
}

fn configured_path(key: &str, default_path: &Path) -> Result<PathBuf, String> {
    optional_non_empty_env_path(key)
        .map(|path| path.unwrap_or_else(|| default_path.to_path_buf()))
        .map_err(|error| error.to_string())
}

fn path_string(path: &Path) -> Result<String, String> {
    path.to_str()
        .map(str::to_string)
        .ok_or_else(|| format!("Sidecar 环境路径不是有效 Unicode: {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_prompt_service_does_not_resolve_or_receive_prompt_resources() {
        let directory = tempfile::tempdir().unwrap();
        let config = AppConfig {
            data_dir: directory.path().join("data"),
            ..AppConfig::default()
        };
        let mut env = HashMap::new();
        apply_common_sidecar_env(
            &mut env,
            &config,
            "export",
            Path::new("/fixture/a4n-export-service"),
        )
        .unwrap();
        assert!(!env.contains_key(PROMPT_SERVICE_PROMPTS_DIR_ENV));
        assert!(!env.contains_key(EMBEDDING_CACHE_DIR_ENV));
        assert!(!env.contains_key("A4N_RAG_SERVICE_DATA_DIR"));
        assert!(!env.contains_key("A4N_QDRANT_URL"));
        assert!(!env.contains_key("ORT_DYLIB_PATH"));
        assert_eq!(env["A4N_DATA_DIR"], config.data_dir.to_str().unwrap());
    }
}
