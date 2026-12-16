use std::collections::HashMap;

use a4n_error::AppError;
use a4n_prompt::rendering::PromptRenderer;
use async_trait::async_trait;

use super::OrchestratorContext;

#[async_trait]
impl PromptRenderer for OrchestratorContext {
    async fn render_request_definition(
        &self,
        call_key: &str,
        template_name: &str,
        variables: &HashMap<String, serde_json::Value>,
        project_id: Option<i64>,
    ) -> Result<a4n_domain::prompt::PromptDefinition, AppError> {
        self.render_request_definition_validated(
            &(self.prompt_context_source)(),
            call_key,
            template_name,
            variables,
            project_id,
        )
        .await
    }

    async fn render_prompt(
        &self,
        template_name: &str,
        variables: &HashMap<String, serde_json::Value>,
        project_id: Option<i64>,
    ) -> Result<String, AppError> {
        let call_key = self.prompt_default_assembly_call_key(template_name);
        self.render_prompt_for_call_validated(
            &(self.prompt_context_source)(),
            &call_key,
            template_name,
            variables,
            project_id,
        )
        .await
    }

    async fn render_prompt_for_call(
        &self,
        call_key: &str,
        template_name: &str,
        variables: &HashMap<String, serde_json::Value>,
        project_id: Option<i64>,
    ) -> Result<String, AppError> {
        self.render_prompt_for_call_validated(
            &(self.prompt_context_source)(),
            call_key,
            template_name,
            variables,
            project_id,
        )
        .await
    }
}
