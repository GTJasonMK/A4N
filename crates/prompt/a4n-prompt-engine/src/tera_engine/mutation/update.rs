use a4n_error::AppError;

use crate::engine::{PromptEntry, PromptVersion};

use super::super::TeraPromptEngine;
use super::super::version::bump_version;
use super::validation::{normalize_prompt_update_author, validate_prompt_update_content};

impl TeraPromptEngine {
    pub async fn update(
        &self,
        name: &str,
        content: String,
        author: &str,
    ) -> Result<PromptEntry, AppError> {
        self.update_expected(name, content, author, None).await
    }

    pub async fn update_expected(
        &self,
        name: &str,
        content: String,
        author: &str,
        expected_version: Option<&str>,
    ) -> Result<PromptEntry, AppError> {
        validate_prompt_update_content(&content)?;
        let _update_guard = self.update_lock.lock().await;

        let current = {
            let entries = self.entries.read();
            entries
                .get(name)
                .cloned()
                .ok_or_else(|| Self::prompt_not_found(name))?
        };
        if expected_version.is_some_and(|version| version != current.version) {
            return Err(AppError::InvalidState {
                current: current.version,
                operation: "保存提示词：内容已被其他会话修改，请读取最新版本后合并".into(),
            });
        }
        if a4n_prompt::definition::equivalent_source(&current.content, &content)
            .map_err(AppError::InvalidArgument)?
        {
            return Ok(current);
        }
        self.validate_definition_updates(&[(name.to_owned(), content.clone())])?;

        let author = normalize_prompt_update_author(author)?;
        let planned_version = bump_version(&current.version);
        let is_modified =
            !a4n_prompt::definition::equivalent_source(&content, &self.original_content(name)?)
                .map_err(AppError::InvalidArgument)?;

        // 持久化成功后才提交运行时状态，避免 Err 后内存已变。
        if let Some(store) = &self.git_store {
            let message = format!("{author}: 更新 {name} → v{planned_version}");
            let store_clone = store.clone();
            let name_clone = name.to_string();
            let commit_content = content.clone();
            tokio::task::spawn_blocking(move || {
                store_clone.commit_prompt(&name_clone, &commit_content, &message)
            })
            .await
            .map_err(|e| AppError::Internal(anyhow::anyhow!("git commit task 失败: {e}")))??;
        }

        // parking_lot 的 WriteGuard 不是 Send，必须在 await 之后重新进入块作用域。
        let result = {
            let mut entries = self.entries.write();
            let entry = entries
                .get_mut(name)
                .ok_or_else(|| Self::prompt_not_found(name))?;
            let prev_version = PromptVersion {
                version: entry.version.clone(),
                timestamp: entry.modified_at,
                author: author.clone(),
                message: format!("更新前版本: {}", entry.version),
                content_snapshot: entry.content.clone(),
            };
            self.version_log
                .write()
                .entry(name.to_string())
                .or_default()
                .push(prev_version);
            entry.version = planned_version;
            entry.content = content;
            entry.is_modified = is_modified;
            entry.modified_at = chrono::Utc::now().naive_utc();
            entry.clone()
        };
        Ok(result)
    }
}
