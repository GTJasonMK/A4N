use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::RwLock;
use tokio::sync::Mutex;

use a4n_error::AppError;

use crate::engine::{PromptEntry, PromptVersion};

/// 全局模板与版本；项目配置由调用方以独立快照解析。
pub struct TeraPromptEngine {
    pub(super) entries: Arc<RwLock<HashMap<String, PromptEntry>>>,
    pub(super) original_contents: Arc<RwLock<HashMap<String, String>>>,
    pub(super) version_log: Arc<RwLock<HashMap<String, Vec<PromptVersion>>>>,
    pub(super) update_lock: Arc<Mutex<()>>,
    pub(super) git_store: Option<Arc<dyn crate::version_store::PromptVersionStore>>,
    pub(super) defaults_dir: Arc<RwLock<Option<PathBuf>>>,
    pub(super) registry: Arc<RwLock<crate::registry::PromptRegistry>>,
}

impl TeraPromptEngine {
    pub fn new() -> Self {
        Self {
            entries: Arc::new(RwLock::new(HashMap::new())),
            original_contents: Arc::new(RwLock::new(HashMap::new())),
            version_log: Arc::new(RwLock::new(HashMap::new())),
            update_lock: Arc::new(Mutex::new(())),
            git_store: None,
            defaults_dir: Arc::new(RwLock::new(None)),
            registry: Arc::new(RwLock::new(crate::registry::PromptRegistry::empty())),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_defaults(defaults: Vec<PromptEntry>) -> Result<Self, AppError> {
        let engine = Self::new();
        {
            let mut entries = engine.entries.write();
            let mut originals = engine.original_contents.write();
            for entry in defaults {
                a4n_prompt::definition::parse_definition(&entry.content)
                    .map_err(AppError::InvalidArgument)?;
                originals.insert(entry.name.clone(), entry.content.clone());
                entries.insert(entry.name.clone(), entry);
            }
        }
        engine.validate_definition_updates(&[])?;
        Ok(engine)
    }

    pub(super) fn prompt_not_found(name: &str) -> AppError {
        AppError::NotFound(format!("提示词不存在：{name}"))
    }

    pub(super) fn original_content(&self, name: &str) -> Result<String, AppError> {
        self.original_contents
            .read()
            .get(name)
            .cloned()
            .ok_or_else(|| AppError::Internal(anyhow::anyhow!("提示词缺少原始内容：{name}")))
    }
}

impl Default for TeraPromptEngine {
    fn default() -> Self {
        Self::new()
    }
}
