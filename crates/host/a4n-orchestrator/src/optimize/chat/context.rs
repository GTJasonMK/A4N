use std::collections::HashMap;

use a4n_domain::project::OptimizationSessionRecord;
use a4n_error::AppError;
use serde_json::Value;

use crate::optimize::context::{build_content_optimization_context, optimization_context_manifest};
use crate::optimize::messages::{
    build_content_optimization_chat_user_message, optimization_chat_history,
};
use crate::optimize::runtime_tools::optimization_runtime_tool_specs_for_prompt;
use crate::optimize::{OptimizationAgentPermissions, OrchestratorContext};
use a4n_prompt::rendering::PromptRenderer;

pub(super) struct ChatAgentContext {
    pub(super) permissions: OptimizationAgentPermissions,
    pub(super) chat_context: Value,
    context_manifest: Value,
    conversation_history: Value,
}

impl OrchestratorContext {
    pub(super) async fn build_chat_agent_context(
        &self,
        session: &OptimizationSessionRecord,
        permissions: &OptimizationAgentPermissions,
    ) -> Result<ChatAgentContext, AppError> {
        let (previous_turns_result, analysis_context_result) = futures::join!(
            self.list_turns(session.id),
            build_content_optimization_context(
                self.database.executor(),
                session.project_id,
                session.chapter_id,
                permissions,
            ),
        );
        let previous_turns = previous_turns_result?;
        let conversation_history = optimization_chat_history(&previous_turns);
        let analysis_context = analysis_context_result?;
        let context_manifest = optimization_context_manifest(&analysis_context);
        Ok(ChatAgentContext {
            permissions: permissions.clone(),
            chat_context: analysis_context,
            context_manifest,
            conversation_history,
        })
    }

    pub(super) async fn build_chat_agent_prompt_bundle(
        &self,
        session: &OptimizationSessionRecord,
        user_text: &str,
        chat_context: &ChatAgentContext,
        prompt_renderer: &dyn PromptRenderer,
    ) -> Result<(a4n_domain::prompt::PromptDefinition, String), AppError> {
        let mut prompt_vars = HashMap::new();
        prompt_vars.insert(
            "tools_prompt".to_string(),
            serde_json::to_string(&optimization_runtime_tool_specs_for_prompt())?.into(),
        );
        let system_prompt = prompt_renderer
            .render_request_definition(
                "OptimizeService.send_user_message",
                "content_optimization_chat",
                &prompt_vars,
                Some(session.project_id),
            )
            .await?;
        let base_user_message = build_content_optimization_chat_user_message(
            user_text,
            session,
            &chat_context.permissions,
            &chat_context.conversation_history,
            &chat_context.context_manifest,
        )?;
        Ok((system_prompt, base_user_message))
    }
}
