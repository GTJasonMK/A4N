use std::path::Path;

use a4n_error::AppError;

use crate::{GitPromptStore, backup_prompt_repository, restore_prompt_repository};

impl GitPromptStore {
    /// Archive and verify restoration before publishing the new defaults, once per repository.
    pub fn open_with_definition_defaults(
        path: std::path::PathBuf,
        defaults: &[(String, String)],
    ) -> Result<Self, AppError> {
        for (_, content) in defaults {
            a4n_prompt::definition::parse_definition(content).map_err(AppError::InvalidArgument)?;
        }
        let store = Self::open_or_init(path.clone())?;
        let marker = path.join(".git/a4n-prompt-definition-v1");
        let phase = match std::fs::read_to_string(&marker) {
            Ok(value) => value,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(AppError::Io(error)),
        };
        if phase == "complete\n" {
            return Ok(store);
        }
        if !phase.is_empty() && phase != "archive_verified\n" {
            return Err(AppError::InvalidArgument(
                "提示词升级记录无效，停止启动以保留原配置".into(),
            ));
        }
        let archive = path.with_extension("before-prompt-definition-v1");
        if phase.is_empty() {
            if !archive.exists() {
                backup_prompt_repository(&path, &archive)?;
            }
            if !same_tree(&path, &archive)? {
                return Err(AppError::InvalidArgument(format!(
                    "提示词归档与原仓库不一致：{}",
                    archive.display()
                )));
            }
            let restored = path.with_extension("verify-prompt-definition-v1");
            if restored.exists() {
                // This directory is solely the interrupted restore probe, never an active repository.
                if !same_tree(&archive, &restored)? {
                    return Err(AppError::InvalidArgument(
                        "提示词恢复验证目录不完整，请核对归档后恢复升级".into(),
                    ));
                }
            } else {
                restore_prompt_repository(&archive, &restored)?;
            }
            if !same_tree(&archive, &restored)? {
                return Err(AppError::InvalidArgument(
                    "提示词归档恢复验证失败，未切换默认配置".into(),
                ));
            }
            std::fs::remove_dir_all(&restored).map_err(AppError::Io)?;
            write_phase(&marker, "archive_verified\n")?;
        } else {
            // A verified archive must remain readable when resuming after a failed commit.
            git2::Repository::open(&archive).map_err(|error| {
                AppError::InvalidArgument(format!(
                    "无法恢复已验证的提示词归档 {}：{error}",
                    archive.display()
                ))
            })?;
        }
        store.commit_prompts(defaults, "system: adopt prompt definitions v1")?;
        for (name, content) in defaults {
            if store.latest(name)?.as_deref() != Some(content) {
                return Err(AppError::InvalidArgument(format!(
                    "提示词升级提交核对失败：{name}"
                )));
            }
        }
        write_phase(&marker, "complete\n")?;
        Ok(store)
    }
}

fn write_phase(path: &Path, phase: &str) -> Result<(), AppError> {
    let staging = path.with_extension("tmp");
    std::fs::write(&staging, phase).map_err(AppError::Io)?;
    std::fs::rename(staging, path).map_err(AppError::Io)
}

fn same_tree(left: &Path, right: &Path) -> Result<bool, AppError> {
    let entries = |path: &Path| -> Result<
        std::collections::BTreeMap<std::ffi::OsString, std::fs::FileType>,
        AppError,
    > {
        std::fs::read_dir(path)
            .map_err(AppError::Io)?
            .map(|entry| {
                let entry = entry.map_err(AppError::Io)?;
                Ok((entry.file_name(), entry.file_type().map_err(AppError::Io)?))
            })
            .collect()
    };
    let left_entries = entries(left)?;
    let right_entries = entries(right)?;
    if left_entries.keys().ne(right_entries.keys()) {
        return Ok(false);
    }
    for (name, kind) in left_entries {
        let other = &right_entries[&name];
        if kind.is_symlink() || other.is_symlink() {
            return Err(AppError::InvalidArgument("提示词归档不支持符号链接".into()));
        }
        if kind.is_dir() && other.is_dir() {
            if !same_tree(&left.join(&name), &right.join(&name))? {
                return Ok(false);
            }
        } else if kind.is_file() && other.is_file() {
            if std::fs::read(left.join(&name)).map_err(AppError::Io)?
                != std::fs::read(right.join(&name)).map_err(AppError::Io)?
            {
                return Ok(false);
            }
        } else {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archives_committed_and_unsaved_content_then_preserves_new_edits_on_restart() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("prompts.git");
        let old = GitPromptStore::open_or_init(path.clone()).unwrap();
        old.commit_prompt("test", "old committed", "old").unwrap();
        std::fs::write(path.join("test.md"), "unsaved work").unwrap();
        drop(old);
        let engine = a4n_prompt_engine::TeraPromptEngine::from_directory(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../prompts"),
        )
        .unwrap();
        let definition = engine.get("writing").unwrap().content;
        let defaults = vec![("test".into(), definition.clone())];
        let store = GitPromptStore::open_with_definition_defaults(path.clone(), &defaults).unwrap();
        assert_eq!(store.latest("test").unwrap(), Some(definition));
        let archive = path.with_extension("before-prompt-definition-v1");
        assert_eq!(
            std::fs::read_to_string(archive.join("test.md")).unwrap(),
            "unsaved work"
        );
        assert_eq!(
            GitPromptStore::open_or_init(archive)
                .unwrap()
                .latest("test")
                .unwrap()
                .as_deref(),
            Some("old committed")
        );
        store.commit_prompt("test", "new custom", "custom").unwrap();
        drop(store);
        let store = GitPromptStore::open_with_definition_defaults(path, &defaults).unwrap();
        assert_eq!(store.latest("test").unwrap().as_deref(), Some("new custom"));
    }
}
