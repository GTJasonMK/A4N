use std::sync::Arc;

use a4n_config::app_config::AppConfig;
use a4n_prompt_client::PromptClient;
use a4n_prompt_engine::TeraPromptEngine;

pub(super) fn create_embedded_prompt_client(
    config: &AppConfig,
) -> Result<Arc<dyn PromptClient>, a4n_error::AppError> {
    let prompts_dir = crate::prompt_resources::bundled_prompts_dir(&config.data_dir)
        .map_err(a4n_error::AppError::ConfigError)?;
    let base = TeraPromptEngine::from_directory(&prompts_dir)?;
    #[cfg(feature = "embedded-prompt-git")]
    let engine = {
        let defaults = base
            .list_all()
            .into_iter()
            .map(|entry| (entry.name, entry.content))
            .collect::<Vec<_>>();
        base.with_git_store(Arc::new(
            a4n_prompt_git::GitPromptStore::open_with_definition_defaults(
                config.data_dir.join("prompts.git"),
                &defaults,
            )?,
        ))?
    };
    #[cfg(not(feature = "embedded-prompt-git"))]
    let engine = base;
    Ok(Arc::new(engine))
}
