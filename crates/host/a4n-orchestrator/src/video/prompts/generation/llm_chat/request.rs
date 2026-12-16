use std::collections::HashMap;

use serde_json::Value;

use a4n_error::AppError;
use a4n_llm_context::{LlmContextManifest, context_aware_prompt_request};
use a4n_llm_provider_contract::provider::{ChatRequest, LlmTraceContext, UsageInfo};
use a4n_prompt::rendering::PromptRenderer;

use super::super::VIDEO_PROMPT_ASSEMBLY_CALL_KEY;
use super::contracts::VideoPromptLlmCallTraceContext;

const VIDEO_PROMPT_WORKFLOW: &str = "video_prompt_generation";

async fn build_video_prompt_request(
    prompt_renderer: &dyn PromptRenderer,
    prompt_name: &str,
    project_id: i64,
    variables: &HashMap<String, Value>,
    manifest: LlmContextManifest,
    temperature: f32,
) -> Result<ChatRequest, AppError> {
    let definition = prompt_renderer
        .render_request_definition(
            VIDEO_PROMPT_ASSEMBLY_CALL_KEY,
            prompt_name,
            variables,
            Some(project_id),
        )
        .await?;
    Ok(
        context_aware_prompt_request(definition, manifest, Some(temperature), None)?
            .with_prompt_assembly_key(VIDEO_PROMPT_ASSEMBLY_CALL_KEY)
            .with_json_schema_response_format(
                prompt_name,
                crate::video::prompts::json::output_schema(prompt_name)?,
                false,
            )?
            .with_trace_context(LlmTraceContext {
                project_id: Some(project_id),
                root_project_id: None,
                workflow: VIDEO_PROMPT_WORKFLOW.to_string(),
                step_key: prompt_name.to_string(),
                generation_run_id: None,
                workflow_run_id: None,
                call_key: None,
                input_fingerprint_sha256: None,
                context_plan_json: None,
                context_pack_refs_json: None,
            }),
    )
}

pub(in crate::video::prompts::generation) async fn build_video_prompt_request_with_call_trace(
    prompt_renderer: &dyn PromptRenderer,
    prompt_name: &str,
    project_id: i64,
    variables: &HashMap<String, Value>,
    manifest: LlmContextManifest,
    temperature: f32,
    llm_call_trace: VideoPromptLlmCallTraceContext,
) -> Result<ChatRequest, AppError> {
    let mut request = build_video_prompt_request(
        prompt_renderer,
        prompt_name,
        project_id,
        variables,
        manifest,
        temperature,
    )
    .await?;
    apply_video_prompt_llm_call_trace(prompt_name, &mut request, llm_call_trace)?;
    Ok(request)
}

fn apply_video_prompt_llm_call_trace(
    prompt_name: &str,
    request: &mut ChatRequest,
    llm_call_trace: VideoPromptLlmCallTraceContext,
) -> Result<(), AppError> {
    let trace_context = request
        .trace_context
        .as_mut()
        .ok_or_else(|| AppError::InvalidState {
            current: "missing_llm_trace_context".to_string(),
            operation: format!("绑定视频提示词 LLM 调用上下文 {prompt_name}"),
        })?;
    trace_context.workflow_run_id = Some(llm_call_trace.workflow_run_id);
    trace_context.call_key = Some(llm_call_trace.call_key);
    trace_context.input_fingerprint_sha256 = Some(llm_call_trace.input_fingerprint_sha256);
    Ok(())
}

pub(super) fn log_video_prompt_usage(prompt_name: &str, usage: Option<&UsageInfo>) {
    let Some(usage) = usage else {
        tracing::debug!(
            target: "a4n::video_prompt",
            prompt_name,
            "视频提示词 LLM 未返回 token usage"
        );
        return;
    };
    let cache_hit_tokens = usage.prompt_cache_hit_tokens.unwrap_or(0);
    let cache_miss_tokens = usage.prompt_cache_miss_tokens.unwrap_or(0);
    let cacheable_prompt_tokens = cache_hit_tokens + cache_miss_tokens;
    let cache_hit_ratio = if cacheable_prompt_tokens == 0 {
        None
    } else {
        Some(cache_hit_tokens as f64 / cacheable_prompt_tokens as f64)
    };
    tracing::info!(
        target: "a4n::video_prompt",
        prompt_name,
        prompt_tokens = usage.prompt_tokens,
        completion_tokens = usage.completion_tokens,
        total_tokens = usage.total_tokens,
        prompt_cache_hit_tokens = cache_hit_tokens,
        prompt_cache_miss_tokens = cache_miss_tokens,
        prompt_cache_hit_ratio = cache_hit_ratio,
        "视频提示词 LLM token usage"
    );
}

#[cfg(test)]
mod tests {

    #[tokio::test]
    async fn stage_rules_stay_cached_across_sources_and_are_never_duplicated() {
        use super::*;
        use crate::video::prompts::context::{
            VideoContextManifestInput, build_video_context_manifest,
        };

        struct Renderer(&'static str);
        #[async_trait::async_trait]
        impl PromptRenderer for Renderer {
            async fn render_request_definition(
                &self,
                call_key: &str,
                name: &str,
                variables: &std::collections::HashMap<String, serde_json::Value>,
                project_id: Option<i64>,
            ) -> Result<a4n_domain::prompt::PromptDefinition, a4n_error::AppError> {
                Ok(a4n_domain::prompt::PromptDefinition::text(
                    self.render_prompt_for_call(call_key, name, variables, project_id)
                        .await?,
                ))
            }

            async fn render_prompt(
                &self,
                name: &str,
                _: &HashMap<String, Value>,
                _: Option<i64>,
            ) -> Result<String, AppError> {
                Ok(format!("rules:{name}:{}", self.0))
            }

            async fn render_prompt_for_call(
                &self,
                _: &str,
                name: &str,
                variables: &HashMap<String, Value>,
                project_id: Option<i64>,
            ) -> Result<String, AppError> {
                self.render_prompt(name, variables, project_id).await
            }
        }
        let vars = HashMap::new();
        let mut requests = Vec::new();
        for (name, content, version) in [
            ("chapter_video_segment_plan", "镜头甲原文", "v1"),
            ("chapter_video_segment_plan", "镜头乙原文", "v1"),
            ("chapter_video_frame_prompts", "镜头甲原文", "v1"),
            ("chapter_video_segment_plan", "镜头甲原文", "v2"),
        ] {
            let renderer = Renderer(version);
            let source = crate::video::ChapterVideoSourceContext {
                content,
                summary: None,
                analysis: None,
            };
            let manifest = build_video_context_manifest(VideoContextManifestInput {
                prompt_renderer: &renderer,
                project_id: 1,
                variables: &vars,
                source: &source,
                prompt_names: &[name],
                previous_outputs: &[],
                project_context: None,
                dynamic_user_content: "当前任务参数".into(),
            })
            .await
            .unwrap();
            let mut request = build_video_prompt_request(&renderer, name, 1, &vars, manifest, 0.2)
                .await
                .unwrap();
            a4n_llm_context::preview_context_aware_chat_request(&mut request, 100_000, 8192)
                .unwrap();
            assert_eq!(
                request.messages[0]
                    .content
                    .matches(&format!("rules:{name}"))
                    .count(),
                1
            );
            assert!(
                !request.messages[1]
                    .content
                    .contains(&format!("rules:{name}"))
            );
            assert_eq!(request.messages[1].content.matches(content).count(), 1);
            assert!(
                !request.messages[1]
                    .content
                    .contains("video_prompt_rule_hashes")
            );
            assert!(
                !request.messages[1]
                    .content
                    .contains("rules:chapter_video_builder_rules")
            );
            requests.push(request);
        }
        assert_eq!(
            serde_json::to_value(&requests[0].messages[0]).unwrap(),
            serde_json::to_value(&requests[1].messages[0]).unwrap()
        );
        assert_ne!(
            requests[0].messages[0].content,
            requests[2].messages[0].content
        );
        let manifest =
            |index: usize| &requests[index].context_manifest_json.as_ref().unwrap()["packs"][0];
        assert_ne!(manifest(0)["config_hash"], manifest(2)["config_hash"]);
        assert_eq!(manifest(0)["variants"], manifest(2)["variants"]);
        assert_ne!(manifest(0)["config_hash"], manifest(3)["config_hash"]);
        assert_eq!(manifest(0)["variants"], manifest(3)["variants"]);
        assert!(!requests[0].messages[1].content.contains("rules:stage_b"));
    }
}
