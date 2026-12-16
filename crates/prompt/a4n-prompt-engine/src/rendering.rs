use std::collections::HashMap;

use a4n_error::AppError;
use a4n_prompt_contract::rendering::PromptRenderer;
use serde_json::Value;

use crate::TeraPromptEngine;

#[async_trait::async_trait]
impl PromptRenderer for TeraPromptEngine {
    async fn render_request_definition(
        &self,
        _call_key: &str,
        template_name: &str,
        variables: &HashMap<String, Value>,
        project_id: Option<i64>,
    ) -> Result<a4n_domain::prompt::PromptDefinition, AppError> {
        self.render_request_definition(template_name, variables, project_id)
    }

    async fn render_prompt(
        &self,
        template_name: &str,
        variables: &HashMap<String, Value>,
        project_id: Option<i64>,
    ) -> Result<String, AppError> {
        self.render(template_name, variables, project_id)
    }

    async fn render_prompt_for_call(
        &self,
        _call_key: &str,
        template_name: &str,
        variables: &HashMap<String, Value>,
        project_id: Option<i64>,
    ) -> Result<String, AppError> {
        self.render(template_name, variables, project_id)
    }
}
