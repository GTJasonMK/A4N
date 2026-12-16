use super::{
    TeraPromptEngine,
    variables::{required_template_variables, template_variable_access_paths},
};
use a4n_error::AppError;

impl TeraPromptEngine {
    pub fn describe(
        &self,
        names: &[String],
        resolve_imports: bool,
    ) -> Result<a4n_prompt_contract::PromptDescriptionsOutput, a4n_error::AppError> {
        let mut prompts = std::collections::HashMap::new();
        for name in names {
            if name.is_empty() || name != name.trim() || prompts.contains_key(name) {
                return Err(a4n_error::AppError::InvalidArgument(
                    "提示词名称必须非空、无首尾空白且不重复".into(),
                ));
            }
            self.get(name)?;
            let default_definition = if resolve_imports {
                self.resolved_default_definition(name)?
            } else {
                self.default_definition(name)?
            };
            prompts.insert(
                name.clone(),
                a4n_prompt_contract::PromptDescription {
                    default_definition,
                    assembly_call_keys: self.registry_assembly_call_keys(name),
                },
            );
        }
        Ok(a4n_prompt_contract::PromptDescriptionsOutput { prompts })
    }

    pub fn registry_assembly_call_keys(&self, prompt_name: &str) -> Vec<String> {
        self.registry
            .read()
            .get(prompt_name)
            .map(|entry| entry.assembly_call_keys.clone())
            .unwrap_or_default()
    }

    pub fn template_variables(
        &self,
        prompt_name: &str,
        project_id: Option<i64>,
    ) -> Result<Vec<String>, AppError> {
        required_template_variables(&self.definition_source(prompt_name, project_id)?)
            .map_err(|error| AppError::InvalidArgument(format!("提示词变量解析失败：{error}")))
    }

    pub fn template_variable_access_paths(
        &self,
        prompt_name: &str,
        project_id: Option<i64>,
    ) -> Result<Vec<Vec<String>>, AppError> {
        template_variable_access_paths(&self.definition_source(prompt_name, project_id)?)
            .map_err(|error| AppError::InvalidArgument(format!("提示词变量解析失败：{error}")))
    }
}
