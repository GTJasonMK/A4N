use a4n_api_contract::video::{
    DownstreamConflictStrategy, OptimizeChapterVideoPromptInput, UpdateChapterVideoPromptInput,
    VideoPromptDeletionEffects, VideoPromptMutation, VideoPromptMutationOutcome,
};
use a4n_db::{
    generation::{
        GenerationRunCheckpointContext, RecordCompletedGenerationRunWithCheckpointInput,
        generation_checkpoint_fingerprint_sha256,
    },
    workflow::{self, CompletedLlmCallCheckpoint, CompletedLlmCallCheckpointInput},
};
use a4n_domain::generation::RecordCompletedGenerationRunInput;
use a4n_domain::llm::parse_strict_json_response;
use a4n_domain::prompt_language::prompt_type_uses_prompt_output_language;
use a4n_domain::video_prompt as chapter_video_prompt;
use a4n_domain::video_prompt::ChapterVideoPromptRecord;
use a4n_domain::{
    prompt_language::{
        PromptOutputLanguage, prompt_output_language_from_instruction,
        with_prompt_output_language_metadata,
    },
    source_text_hash as source_content_sha256,
};
use a4n_error::AppError;
use a4n_llm_context::{
    COMPRESSION_FULL_RAW, ContextAwareJsonPromptDraft, LlmContextLedger, LlmContextLedgerPackDraft,
};
use a4n_llm_provider_contract::provider::LlmTraceContext;
use a4n_video_contract::{
    chapter_generation::expected_contract_version,
    prompt_text::{
        API_PROMPT_UPLOAD_STATUS_TERMS, INTERNAL_VIDEO_PROMPT_TERMS, MIN_FRAME_PROMPT_CHARS,
        MIN_PROVIDER_MOTION_PROMPT_CHARS, MIN_PROVIDER_VISUAL_PROMPT_CHARS,
        validate_direct_prompt_text, validate_provider_model_text,
    },
};
use a4n_video_host_contract::{
    prompt_optimization::{
        OPTIMIZATION_PROMPT_NAME, OPTIMIZATION_USER_PROMPT_NAME, OptimizedVideoPromptFields,
        VIDEO_PROMPT_OPTIMIZATION_ASSEMBLY_CALL_KEY, VideoPromptOptimizationHost,
        VideoPromptOptimizationValidator, video_prompt_optimization_call_key,
        video_prompt_optimization_output_schema,
    },
    prompt_output::validate_chat_video_prompt_text,
};
use a4n_workflow_core::ensure_checkpoint_parsed_output_matches;
use serde_json::{Value, json};

use crate::{
    VideoRecordApplication,
    prompt_mutation::{OptimizationPublication, OptimizationTarget},
};

struct PreparedVideoPromptOptimization {
    prompt: ChapterVideoPromptRecord,
    prompt_kind: VideoPromptOptimizationKind,
    downstream_strategy: DownstreamConflictStrategy,
    expected_deletion: Option<VideoPromptDeletionEffects>,
    expected_updated_at: String,
    prompt_output_language: PromptOutputLanguage,
    optimized_metadata: Value,
    call_key: String,
    input_fingerprint_json: Value,
    messages_json: Value,
    input_variables_json: Value,
    source_refs_json: Value,
    media_refs_json: Option<Value>,
}

struct VideoPromptOptimizationCallResult {
    response_text: String,
    response_usage_json: Option<Value>,
    response_finish_reason: Option<String>,
    visual_prompt: String,
    motion_prompt: Option<String>,
    negative_prompt: Option<String>,
}

struct ValidatedVideoPromptOptimization {
    parsed: OptimizedVideoPromptFields,
    visual_prompt: String,
    motion_prompt: Option<String>,
    negative_prompt: Option<String>,
}

struct OptimizationValidator<'a> {
    prompt: &'a ChapterVideoPromptRecord,
    kind: VideoPromptOptimizationKind,
    language: PromptOutputLanguage,
    output: Option<ValidatedVideoPromptOptimization>,
}

#[async_trait::async_trait]
impl VideoPromptOptimizationValidator for OptimizationValidator<'_> {
    async fn validate(&mut self, raw: &str) -> Result<(), AppError> {
        self.output = None;
        let parsed = parse_strict_json_response(raw, "视频提示词优化")?;
        self.output = Some(validate_video_prompt_optimization(
            self.prompt,
            self.kind,
            parsed,
            self.language,
        )?);
        Ok(())
    }
}

impl VideoRecordApplication {
    pub(super) async fn optimize_video_prompt_with_host(
        &self,
        user_id: i64,
        project_scope: Option<i64>,
        prompt_id: i64,
        input: OptimizeChapterVideoPromptInput,
        host: &mut dyn VideoPromptOptimizationHost,
    ) -> Result<VideoPromptMutationOutcome, AppError> {
        let target = self
            .prepare_optimization(user_id, project_scope, prompt_id, &input)
            .await?;
        let prepared = self
            .prepare_video_prompt_optimization(target, input, host)
            .await?;
        let run = host
            .begin(a4n_domain::workflow::UpsertWorkflowRunInput {
                business_key: format!(
                    "video_prompt_optimization:{}:{}",
                    prepared.prompt.project_id, prepared.prompt.id
                ),
                workflow_kind: a4n_video::VIDEO_PROMPT_OPTIMIZATION_WORKFLOW_KIND.into(),
                project_id: Some(prepared.prompt.project_id),
                root_project_id: None,
                source_snapshot_id: None,
                scope_table: Some("chapter_video_prompt".into()),
                scope_id: Some(prepared.prompt.id),
                chapter_id: Some(prepared.prompt.chapter_id),
                mode: Some(prepared.prompt.workflow_mode.clone()),
                input_fingerprint_json: Some(prepared.input_fingerprint_json.clone()),
                status: a4n_domain::workflow::WORKFLOW_STATUS_RUNNING.into(),
                current_step_key: Some(prepared.call_key.clone()),
                active_task_id: None,
                can_resume: true,
                resume_block_reason: None,
                error_message: None,
            })
            .await?;
        self.execute_video_prompt_optimization(
            user_id,
            run.workflow_run_id,
            run.input_fingerprint_sha256,
            prepared,
            host,
        )
        .await
    }

    async fn prepare_video_prompt_optimization(
        &self,
        target: OptimizationTarget,
        input: OptimizeChapterVideoPromptInput,
        host: &mut dyn VideoPromptOptimizationHost,
    ) -> Result<PreparedVideoPromptOptimization, AppError> {
        let OptimizationTarget {
            prompt,
            expected_deletion,
        } = target;
        let instruction = input.instruction.trim();
        if instruction.is_empty() {
            return Err(AppError::InvalidArgument("优化要求不能为空".to_string()));
        }
        let prompt_kind = video_prompt_optimization_kind(&prompt)?;
        let current_metadata = prompt.metadata_json.clone().ok_or_else(|| {
            AppError::InvalidArgument(format!(
                "视频提示词 #{} 缺少 metadata_json，不能优化",
                prompt.id
            ))
        })?;
        let current_language = PromptOutputLanguage::from_metadata(Some(&current_metadata))?;
        let prompt_output_language = if prompt.timeline_item_id.is_some() {
            let recipe_language = current_metadata
                .get("segment_recipe")
                .and_then(|recipe| recipe.get("prompt_output_language"))
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    AppError::InvalidArgument(
                        "插入片段提示词缺少 segment_recipe.prompt_output_language，不能优化"
                            .to_string(),
                    )
                })?;
            let recipe_language = PromptOutputLanguage::from_code(recipe_language)?;
            let requested = prompt_output_language_from_instruction(instruction, current_language);
            if requested != recipe_language {
                return Err(AppError::InvalidArgument(
                    "插入片段输出语言由 segment_recipe 管理，请修改执行方案后重新生成提示词"
                        .to_string(),
                ));
            }
            recipe_language
        } else {
            prompt_output_language_from_instruction(instruction, current_language)
        };
        let request_json = host
            .prepare(build_video_prompt_optimization_request(
                &prompt,
                instruction,
                prompt_output_language,
                prompt_kind,
            )?)
            .await?;
        let messages_json = request_json
            .get("messages")
            .filter(|value| value.is_array())
            .cloned()
            .ok_or_else(|| AppError::ConfigError("视频提示词优化请求缺少消息审计".into()))?;
        let input_variables_json = json!({
            "instruction": instruction,
            "prompt_id": prompt.id,
            "prompt_type": &prompt.prompt_type,
            "workflow_mode": &prompt.workflow_mode,
            "shot_number": prompt.shot_number,
            "prompt_output_language": prompt_output_language.as_str(),
        });
        let source_refs_json = json!({
            "previous_prompt_id": prompt.id,
            "previous_visual_prompt": &prompt.visual_prompt,
            "previous_motion_prompt": &prompt.motion_prompt,
            "previous_negative_prompt": &prompt.negative_prompt,
        });
        let media_refs_json = prompt.reference_image_ids_json.clone();
        let input_fingerprint_json = json!({
            "prompt_names": [OPTIMIZATION_PROMPT_NAME, OPTIMIZATION_USER_PROMPT_NAME],
            "request": request_json,
            "input_variables": input_variables_json.clone(),
            "source_refs": source_refs_json.clone(),
            "media_refs": media_refs_json.clone(),
        });
        let optimized_metadata =
            with_prompt_output_language_metadata(current_metadata, prompt_output_language);

        Ok(PreparedVideoPromptOptimization {
            call_key: video_prompt_optimization_call_key(prompt.id),
            prompt,
            prompt_kind,
            downstream_strategy: input.downstream_strategy,
            expected_deletion,
            expected_updated_at: input.expected_updated_at,
            prompt_output_language,
            optimized_metadata,
            input_fingerprint_json,
            messages_json,
            input_variables_json,
            source_refs_json,
            media_refs_json,
        })
    }

    async fn execute_video_prompt_optimization(
        &self,
        user_id: i64,
        workflow_run_id: i64,
        input_fingerprint_sha256: String,
        prepared: PreparedVideoPromptOptimization,
        host: &mut dyn VideoPromptOptimizationHost,
    ) -> Result<VideoPromptMutationOutcome, AppError> {
        let generation_input_fingerprint_sha256 =
            generation_checkpoint_fingerprint_sha256(&prepared.input_fingerprint_json)?;
        let mut request_audit_json = prepared.input_fingerprint_json["request"].clone();
        let trace = request_audit_json
            .get_mut("trace_context")
            .and_then(Value::as_object_mut)
            .ok_or_else(|| AppError::ConfigError("视频提示词优化请求缺少 trace".into()))?;
        trace.insert("workflow_run_id".into(), json!(workflow_run_id));
        trace.insert(
            "input_fingerprint_sha256".into(),
            json!(input_fingerprint_sha256),
        );
        workflow::mark_workflow_current_step_summary(
            self.database.executor(),
            workflow_run_id,
            &prepared.call_key,
        )
        .await?;
        let call_result = self
            .run_video_prompt_optimization_call(&prepared, workflow_run_id, host)
            .await?;

        let VideoPromptOptimizationCallResult {
            response_text,
            response_usage_json,
            response_finish_reason,
            visual_prompt,
            motion_prompt,
            negative_prompt,
        } = call_result;
        self.mutate_prompt(
            user_id,
            Some(prepared.prompt.project_id),
            prepared.prompt.id,
            VideoPromptMutation::Update {
                input: UpdateChapterVideoPromptInput {
                    visual_prompt: Some(visual_prompt.clone()),
                    motion_prompt: Some(motion_prompt.clone()),
                    negative_prompt: Some(negative_prompt.clone()),
                    duration_secs: None,
                    downstream_strategy: prepared.downstream_strategy,
                    expected_updated_at: prepared.expected_updated_at,
                },
            },
            Some(OptimizationPublication {
                metadata: prepared.optimized_metadata,
                expected_deletion: prepared.expected_deletion,
                generation_run: RecordCompletedGenerationRunWithCheckpointInput {
                    run: RecordCompletedGenerationRunInput {
                        project_id: prepared.prompt.project_id,
                        workflow: "video_prompt_generation".to_string(),
                        step_key: "optimize_chapter_video_prompt".to_string(),
                        title: "视频提示词优化".to_string(),
                        model_kind: "llm".to_string(),
                        provider: None,
                        model: None,
                        prompt_template_names_json: Some(json!([
                            OPTIMIZATION_PROMPT_NAME,
                            OPTIMIZATION_USER_PROMPT_NAME,
                        ])),
                        prompt_template_hashes_json: None,
                        rendered_messages_json: Some(prepared.messages_json),
                        rendered_prompts_json: None,
                        input_variables_json: Some(prepared.input_variables_json),
                        source_refs_json: Some(prepared.source_refs_json),
                        media_refs_json: prepared.media_refs_json,
                        request_json: Some(request_audit_json),
                        response_summary_json: Some(json!({
                            "visual_prompt_chars": visual_prompt.chars().count(),
                            "motion_prompt_chars": motion_prompt
                                .as_deref()
                                .map(|value| value.chars().count()),
                            "negative_prompt_chars": negative_prompt
                                .as_deref()
                                .map(|value| value.chars().count()),
                        })),
                        targets: Vec::new(),
                    },
                    checkpoint: GenerationRunCheckpointContext {
                        workflow_run_id: Some(workflow_run_id),
                        call_key: Some(prepared.call_key),
                        input_fingerprint_sha256: Some(generation_input_fingerprint_sha256),
                        input_fingerprint_json: Some(prepared.input_fingerprint_json),
                        raw_response_json: Some(json!({
                            "text": response_text,
                            "usage": response_usage_json,
                            "finish_reason": response_finish_reason,
                        })),
                        parsed_output_json: Some(json!({
                            "optimized_fields": {
                                "visual_prompt": visual_prompt,
                                "motion_prompt": motion_prompt,
                                "negative_prompt": negative_prompt,
                            },
                        })),
                        validation_json: None,
                        artifact_refs_json: None,
                        attempt: None,
                    },
                },
            }),
        )
        .await
    }

    async fn run_video_prompt_optimization_call(
        &self,
        prepared: &PreparedVideoPromptOptimization,
        workflow_run_id: i64,
        host: &mut dyn VideoPromptOptimizationHost,
    ) -> Result<VideoPromptOptimizationCallResult, AppError> {
        let PreparedVideoPromptOptimization {
            prompt,
            prompt_kind,
            prompt_output_language,
            call_key,
            input_fingerprint_json,
            ..
        } = prepared;
        let (
            validated,
            response_text,
            save_checkpoint,
            response_usage_json,
            response_finish_reason,
        ) = if let Some(checkpoint) = workflow::load_completed_llm_call_checkpoint(
            &self.database,
            workflow_run_id,
            call_key,
            input_fingerprint_json,
        )
        .await?
        {
            let optimized = video_prompt_optimization_checkpoint_output(
                &checkpoint.parsed_output,
                &checkpoint.response_content,
                call_key,
            )
            .map_err(AppError::InvalidArgument)?;
            let validated = validate_video_prompt_optimization(
                prompt,
                *prompt_kind,
                optimized,
                *prompt_output_language,
            )?;
            (
                validated,
                checkpoint.response_content,
                false,
                checkpoint.usage,
                checkpoint.finish_reason,
            )
        } else {
            let mut validator = OptimizationValidator {
                prompt,
                kind: *prompt_kind,
                language: *prompt_output_language,
                output: None,
            };
            let response = host.model(&mut validator).await?;
            let validated = validator
                .output
                .ok_or_else(|| AppError::ConfigError("Host 未校验视频提示词优化结果".into()))?;
            let response_usage_json = response
                .usage
                .as_ref()
                .map(serde_json::to_value)
                .transpose()?;
            (
                validated,
                response.response_text,
                true,
                response_usage_json,
                response.finish_reason,
            )
        };

        let ValidatedVideoPromptOptimization {
            parsed,
            visual_prompt,
            motion_prompt,
            negative_prompt,
        } = validated;
        if save_checkpoint {
            workflow::save_completed_llm_call_checkpoint(
                &self.database,
                CompletedLlmCallCheckpointInput {
                    workflow_run_id,
                    call_key: call_key.to_string(),
                    call_order: 1,
                    input_fingerprint_json: input_fingerprint_json.clone(),
                    checkpoint: CompletedLlmCallCheckpoint {
                        parsed_output: json!({
                            "visual_prompt": parsed.visual_prompt,
                            "motion_prompt": parsed.motion_prompt,
                            "negative_prompt": parsed.negative_prompt,
                        }),
                        response_content: response_text.clone(),
                        usage: response_usage_json.clone(),
                        finish_reason: response_finish_reason.clone(),
                        artifacts_json: None,
                    },
                },
            )
            .await?;
        }

        Ok(VideoPromptOptimizationCallResult {
            response_text,
            response_usage_json,
            response_finish_reason,
            visual_prompt,
            motion_prompt,
            negative_prompt,
        })
    }
}

fn build_video_prompt_optimization_request(
    prompt: &ChapterVideoPromptRecord,
    instruction: &str,
    prompt_output_language: PromptOutputLanguage,
    prompt_kind: VideoPromptOptimizationKind,
) -> Result<ContextAwareJsonPromptDraft, AppError> {
    let payload = serde_json::to_string(&build_video_prompt_optimization_contract(
        prompt_output_language,
        prompt_kind,
    ))?;
    let current_prompt = video_prompt_optimization_source_artifact(prompt);
    let source_hash = source_content_sha256(&serde_json::to_string(&current_prompt)?);
    let mut ledger = LlmContextLedger::new();
    ledger.add_pack(a4n_llm_context::LlmContextLedgerPackInput {
        scope_kind: "prompt_optimization".into(),
        pack_kind: "source_artifact".into(),
        source_refs_json: Some(json!({
            "source": "chapter_video_prompt",
            "prompt_id": prompt.id,
            "content_sha256": source_hash,
        })),
        config_identity_json: json!({
            "ledger_version": "video_prompt_optimization_context_v1",
            "artifact_kind": "chapter_video_prompt",
        }),
        required: true,
        stable_prefix: true,
        variants: vec![LlmContextLedgerPackDraft::new(
            COMPRESSION_FULL_RAW,
            current_prompt,
        )],
    })?;
    let context_manifest = ledger.into_manifest(
        serde_json::to_string(&json!({"instruction": instruction}))?,
        None,
    );
    let source_fingerprint_sha256 = source_content_sha256(&serde_json::to_string(&json!({
        "prompt_id": prompt.id,
        "source_artifact_sha256": source_hash,
        "instruction": instruction,
        "prompt_output_language": prompt_output_language.as_str(),
        "prompt_names": [OPTIMIZATION_PROMPT_NAME, OPTIMIZATION_USER_PROMPT_NAME],
    }))?);
    Ok(ContextAwareJsonPromptDraft {
        prompt_name: OPTIMIZATION_PROMPT_NAME.into(),
        assembly_call_key: VIDEO_PROMPT_OPTIMIZATION_ASSEMBLY_CALL_KEY.into(),
        variables: std::collections::HashMap::from([("payload".into(), json!(payload))]),
        context_manifest,
        temperature: Some(0.25),
        output_schema: video_prompt_optimization_output_schema(),
        trace_context: LlmTraceContext {
            project_id: Some(prompt.project_id),
            root_project_id: None,
            workflow: a4n_video::VIDEO_PROMPT_OPTIMIZATION_WORKFLOW_KIND.into(),
            step_key: "optimize_chapter_video_prompt".into(),
            generation_run_id: None,
            workflow_run_id: None,
            call_key: Some(video_prompt_optimization_call_key(prompt.id)),
            input_fingerprint_sha256: Some(source_fingerprint_sha256),
            context_plan_json: None,
            context_pack_refs_json: None,
        },
    })
}

fn video_prompt_optimization_source_artifact(prompt: &ChapterVideoPromptRecord) -> Value {
    json!({
        "artifact_kind": "chapter_video_prompt",
        "current_prompt": {
            "prompt_type": prompt.prompt_type.as_str(),
            "workflow_mode": prompt.workflow_mode.as_str(),
            "shot_number": prompt.shot_number,
            "title": prompt.title.as_deref(),
            "scene_summary": prompt.scene_summary.as_deref(),
            "duration_secs": prompt.duration_secs,
            "aspect_ratio": prompt.aspect_ratio.as_deref(),
            "visual_prompt": &prompt.visual_prompt,
            "motion_prompt": prompt.motion_prompt.as_deref(),
            "negative_prompt": prompt.negative_prompt.as_deref(),
        },
    })
}

fn build_video_prompt_optimization_contract(
    prompt_output_language: PromptOutputLanguage,
    prompt_kind: VideoPromptOptimizationKind,
) -> Value {
    json!({
        "context_refs": {
            "current_prompt": "稳定上下文包 source_artifact.current_prompt",
        },
        "prompt_output_language": {
            "code": prompt_output_language.as_str(),
            "instruction": prompt_output_language.instruction(),
        },
        "output_contract": {
            "format": "json_object",
            "required_fields": ["visual_prompt", "motion_prompt", "negative_prompt"],
            "asset_contract": optimized_prompt_asset_contract(prompt_kind, prompt_output_language),
            "field_rules": {
                "visual_prompt": "优化后的画面/主体提示词，不能为空，保留 asset_contract 指定的章节和顺序",
                "motion_prompt": "按 asset_contract 返回完整字符串或 null",
                "negative_prompt": "最终负面提示词；需要保留原值时必须原样返回，最终不需要时返回 null；不得用 null 表示沿用旧值",
            },
            "forbidden": [
                "markdown",
                "code_fence",
                "extra_fields",
                "json_inside_prompt_text",
                "internal_image_id",
                "upload_status_text",
                "motion_timeline_duplicate",
            ],
        },
    })
}

fn optimized_prompt_asset_contract(
    prompt_kind: VideoPromptOptimizationKind,
    prompt_output_language: PromptOutputLanguage,
) -> Value {
    match prompt_kind {
        VideoPromptOptimizationKind::ProviderVideo => json!({
            "kind": "provider_video_prompt",
            "visual_prompt_required_sections": prompt_output_language.visual_sections(),
            "motion_prompt_required_sections": prompt_output_language.motion_sections(),
            "motion_prompt_required": true,
            "motion_prompt_must_not_repeat_timing_breakdown": true,
            "minimum_lengths": {
                "visual_prompt_chars": MIN_PROVIDER_VISUAL_PROMPT_CHARS,
                "motion_prompt_chars": MIN_PROVIDER_MOTION_PROMPT_CHARS,
            },
            "forbidden_terms": {
                "upload_status": API_PROMPT_UPLOAD_STATUS_TERMS,
                "internal_workflow": INTERNAL_VIDEO_PROMPT_TERMS,
            },
        }),
        VideoPromptOptimizationKind::ChatVideo => json!({
            "kind": "chat_video_prompt",
            "visual_prompt_is_chat_prompt": true,
            "visual_prompt_required_sections": prompt_output_language.visual_sections(),
            "motion_prompt_must_be_null": true,
            "required_avoidance_rule": "限制与避免项必须明确禁止背景音乐/配乐/BGM",
            "forbidden_terms": {
                "upload_status": API_PROMPT_UPLOAD_STATUS_TERMS,
                "internal_workflow": INTERNAL_VIDEO_PROMPT_TERMS,
            },
        }),
        VideoPromptOptimizationKind::Frame => json!({
            "kind": "frame_prompt",
            "visual_prompt_is_frame_prompt": true,
            "visual_prompt_required_sections": prompt_output_language.frame_sections(),
            "motion_prompt_must_be_null": true,
            "minimum_lengths": {"visual_prompt_chars": MIN_FRAME_PROMPT_CHARS},
            "forbidden_terms": {
                "internal_workflow": INTERNAL_VIDEO_PROMPT_TERMS,
                "upload_status": API_PROMPT_UPLOAD_STATUS_TERMS,
            },
        }),
    }
}

fn required_optimized_text(value: &str, field: &str) -> Result<String, AppError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidArgument(format!(
            "优化结果 {field} 不能为空"
        )));
    }
    Ok(trimmed.to_string())
}

fn validate_video_prompt_optimization(
    prompt: &ChapterVideoPromptRecord,
    prompt_kind: VideoPromptOptimizationKind,
    parsed: OptimizedVideoPromptFields,
    prompt_output_language: PromptOutputLanguage,
) -> Result<ValidatedVideoPromptOptimization, AppError> {
    let negative_prompt = parsed
        .negative_prompt
        .as_deref()
        .map(|value| required_optimized_text(value, "negative_prompt"))
        .transpose()?;
    let (visual_prompt, motion_prompt) = match prompt_kind {
        VideoPromptOptimizationKind::ProviderVideo => {
            let visual_prompt = validate_provider_model_text(
                &parsed.visual_prompt,
                "visual_prompt",
                prompt.id,
                prompt_output_language,
                MIN_PROVIDER_VISUAL_PROMPT_CHARS,
            )
            .map(str::to_string)
            .map_err(AppError::InvalidArgument)?;
            let motion_prompt = parsed.motion_prompt.as_deref().ok_or_else(|| {
                AppError::InvalidArgument(format!(
                    "优化结果 motion_prompt 不能为空；视频提示词 #{} 生成视频需要运镜与动作提示词",
                    prompt.id
                ))
            })?;
            let motion_prompt = validate_provider_model_text(
                motion_prompt,
                "motion_prompt",
                prompt.id,
                prompt_output_language,
                MIN_PROVIDER_MOTION_PROMPT_CHARS,
            )
            .map(str::to_string)
            .map_err(AppError::InvalidArgument)?;
            (visual_prompt, Some(motion_prompt))
        }
        VideoPromptOptimizationKind::ChatVideo => {
            if parsed.motion_prompt.is_some() {
                return Err(AppError::InvalidArgument(format!(
                    "Chat 视频提示词 #{} 的优化结果 motion_prompt 必须为 null",
                    prompt.id
                )));
            }
            let visual_prompt = required_optimized_text(&parsed.visual_prompt, "visual_prompt")?;
            validate_chat_video_prompt_text(&visual_prompt, prompt_output_language)?;
            (visual_prompt, None)
        }
        VideoPromptOptimizationKind::Frame => {
            if parsed.motion_prompt.is_some() {
                return Err(AppError::InvalidArgument(format!(
                    "帧提示词 #{} 的优化结果 motion_prompt 必须为 null",
                    prompt.id
                )));
            }
            let visual_prompt = validate_provider_model_text(
                &parsed.visual_prompt,
                "frame_prompt",
                prompt.id,
                prompt_output_language,
                MIN_FRAME_PROMPT_CHARS,
            )
            .map(str::to_string)
            .map_err(AppError::InvalidArgument)?;
            (visual_prompt, None)
        }
    };
    if let Some(negative_prompt) = negative_prompt.as_deref() {
        validate_direct_prompt_text(negative_prompt, "视频提示词 negative_prompt")?;
    }
    Ok(ValidatedVideoPromptOptimization {
        parsed,
        visual_prompt,
        motion_prompt,
        negative_prompt,
    })
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;

    fn test_prompt(prompt_type: &str, workflow_mode: &str) -> ChapterVideoPromptRecord {
        let now = Utc::now().naive_utc();
        ChapterVideoPromptRecord {
            id: 9,
            project_id: 1,
            chapter_id: 2,
            style: Some("电影感写实".to_string()),
            prompt_type: prompt_type.to_string(),
            workflow_mode: workflow_mode.to_string(),
            shot_number: 3,
            title: Some("穿过走廊".to_string()),
            scene_summary: Some("主角沿走廊前进并停在门前".to_string()),
            visual_prompt: "现有画面提示词".to_string(),
            motion_prompt: Some("现有运镜提示词".to_string()),
            negative_prompt: Some("现有负面提示词".to_string()),
            duration_secs: 5,
            aspect_ratio: Some("16:9".to_string()),
            reference_image_ids_json: None,
            status: chapter_video_prompt::STATUS_COMPLETED.to_string(),
            generated_video_id: None,
            timeline_item_id: None,
            metadata_json: None,
            created_at: now,
            updated_at: now,
        }
    }

    fn prompt_with_sections(sections: &[&str], body: &str) -> String {
        sections
            .iter()
            .map(|section| format!("{section}\n{body}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn optimization_kind_requires_an_exact_type_and_workflow_pair() {
        assert_eq!(
            video_prompt_optimization_kind(&test_prompt(
                chapter_video_prompt::PROMPT_TYPE_VIDEO,
                chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES,
            ))
            .expect("boundary video prompt should be optimizable"),
            VideoPromptOptimizationKind::ProviderVideo
        );
        assert_eq!(
            video_prompt_optimization_kind(&test_prompt(
                chapter_video_prompt::PROMPT_TYPE_VIDEO,
                chapter_video_prompt::WORKFLOW_MODE_CHAT_VIDEO,
            ))
            .expect("chat video prompt should be optimizable"),
            VideoPromptOptimizationKind::ChatVideo
        );
        assert_eq!(
            video_prompt_optimization_kind(&test_prompt(
                chapter_video_prompt::PROMPT_TYPE_STORYBOARD,
                chapter_video_prompt::WORKFLOW_MODE_STORYBOARD,
            ))
            .expect("storyboard frame prompt should be optimizable"),
            VideoPromptOptimizationKind::Frame
        );
        assert!(
            video_prompt_optimization_kind(&test_prompt(
                chapter_video_prompt::PROMPT_TYPE_STORYBOARD,
                chapter_video_prompt::WORKFLOW_MODE_CHAT_VIDEO,
            ))
            .is_err()
        );
    }

    #[test]
    fn optimization_output_enforces_kind_specific_nullable_fields() {
        let language = PromptOutputLanguage::ZhCn;
        let visual = prompt_with_sections(
            language.visual_sections(),
            "角色身份、服装、空间位置、动作、光线和道具关系保持清晰稳定，不增加片段外事件。",
        );
        let motion = prompt_with_sections(
            language.motion_sections(),
            "镜头平稳跟随角色向前，动作节奏清楚，视线、手部和停顿均与当前表演连续。",
        );
        let frame = prompt_with_sections(
            language.frame_sections(),
            "角色外观、空间锚点、道具位置、构图、光线与画面连续性均清晰稳定。",
        );
        let chat = prompt_with_sections(
            language.visual_sections(),
            "角色身份、空间关系、镜头动作和稳定尾态均清楚；镜头 1：角色从门口向前移动并停在画面中央；不要配背景音乐。",
        );

        let provider = validate_video_prompt_optimization(
            &test_prompt(
                chapter_video_prompt::PROMPT_TYPE_VIDEO,
                chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES,
            ),
            VideoPromptOptimizationKind::ProviderVideo,
            OptimizedVideoPromptFields {
                visual_prompt: visual,
                motion_prompt: Some(motion),
                negative_prompt: None,
            },
            language,
        )
        .expect("provider prompt should require and retain motion_prompt");
        assert!(provider.motion_prompt.is_some());
        assert!(provider.negative_prompt.is_none());

        validate_video_prompt_optimization(
            &test_prompt(
                chapter_video_prompt::PROMPT_TYPE_VIDEO,
                chapter_video_prompt::WORKFLOW_MODE_CHAT_VIDEO,
            ),
            VideoPromptOptimizationKind::ChatVideo,
            OptimizedVideoPromptFields {
                visual_prompt: chat,
                motion_prompt: None,
                negative_prompt: None,
            },
            language,
        )
        .expect("chat prompt should require a null motion_prompt");

        validate_video_prompt_optimization(
            &test_prompt(
                chapter_video_prompt::PROMPT_TYPE_STORYBOARD,
                chapter_video_prompt::WORKFLOW_MODE_STORYBOARD,
            ),
            VideoPromptOptimizationKind::Frame,
            OptimizedVideoPromptFields {
                visual_prompt: frame,
                motion_prompt: None,
                negative_prompt: None,
            },
            language,
        )
        .expect("frame prompt should require a null motion_prompt");

        assert!(
            serde_json::from_value::<OptimizedVideoPromptFields>(json!({
                "visual_prompt": "完整提示词",
                "negative_prompt": null,
            }))
            .is_err()
        );
        assert!(
            serde_json::from_value::<OptimizedVideoPromptFields>(json!({
                "visual_prompt": "完整提示词",
                "motion_prompt": null,
            }))
            .is_err()
        );
    }

    #[test]
    fn optimization_separates_stable_source_from_instruction() {
        let prompt = test_prompt(
            chapter_video_prompt::PROMPT_TYPE_VIDEO,
            chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES,
        );
        let first = build_video_prompt_optimization_request(
            &prompt,
            "让镜头动作更具体，但不要改变空间关系",
            PromptOutputLanguage::ZhCn,
            VideoPromptOptimizationKind::ProviderVideo,
        )
        .unwrap();
        let [source] = first.context_manifest.packs.as_slice() else {
            panic!("优化请求只应包含一个源提示词上下文包");
        };
        assert!(source.stable_prefix && source.required);
        assert_eq!(source.source_refs_json.as_ref().unwrap()["prompt_id"], 9);
        let [variant] = source.variants.as_slice() else {
            panic!("源提示词应保留完整内容");
        };
        let current_prompt = &variant.canonical_content_json["current_prompt"];
        assert_eq!(current_prompt["visual_prompt"], prompt.visual_prompt);
        assert_eq!(current_prompt["aspect_ratio"], "16:9");
        assert_eq!(
            serde_json::from_str::<Value>(&first.context_manifest.dynamic_user_content).unwrap(),
            json!({"instruction": "让镜头动作更具体，但不要改变空间关系"})
        );
        for term in INTERNAL_VIDEO_PROMPT_TERMS {
            assert!(first.variables["payload"].as_str().unwrap().contains(term));
        }
        let second = build_video_prompt_optimization_request(
            &prompt,
            "缩短背景介绍",
            PromptOutputLanguage::ZhCn,
            VideoPromptOptimizationKind::ProviderVideo,
        )
        .unwrap();
        assert_eq!(first.variables, second.variables);
        assert_eq!(first.context_manifest.packs, second.context_manifest.packs);
        assert_ne!(
            first.trace_context.input_fingerprint_sha256,
            second.trace_context.input_fingerprint_sha256
        );
    }
}

#[cfg(test)]
#[test]
fn model_contract_matrix() {
    let schema =
        a4n_video_host_contract::prompt_optimization::video_prompt_optimization_output_schema();
    let validator = a4n_domain::json_contract::OutputSchemaValidator::new(&schema).unwrap();
    assert!(
        validator
            .validate(&json!({"visual_prompt":"画面","motion_prompt":null,"negative_prompt":null}))
            .is_ok()
    );
    assert!(
        validator
            .validate(&json!({"visual_prompt":"画面"}))
            .is_err()
    );
    a4n_test_support::model_contract::emit_schema(OPTIMIZATION_PROMPT_NAME, schema);
}

fn video_prompt_optimization_checkpoint_output(
    parsed_output: &Value,
    response_content: &str,
    call_key: &str,
) -> Result<OptimizedVideoPromptFields, String> {
    let response_parsed = parse_strict_json_response::<OptimizedVideoPromptFields>(
        response_content,
        "视频提示词优化 checkpoint",
    )
    .map_err(|error| error.to_string())?;
    let checkpoint_parsed: OptimizedVideoPromptFields =
        serde_json::from_value(parsed_output.clone())
            .map_err(|err| format!("{call_key}.parsed_output 字段不符合要求: {err}"))?;
    ensure_checkpoint_parsed_output_matches(
        &checkpoint_parsed,
        &response_parsed,
        &format!("视频提示词优化 {call_key}"),
    )
    .map_err(|error| error.to_string())?;
    Ok(response_parsed)
}

#[cfg(test)]
mod checkpoint_tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn checkpoint_requires_the_raw_response_and_parsed_output_to_match() {
        let checkpoint = json!({
            "response_content": r#"{"visual_prompt":"画面","motion_prompt":null,"negative_prompt":null}"#,
            "parsed_output": {
                "visual_prompt": "另一份画面",
                "motion_prompt": null,
                "negative_prompt": null,
            },
            "usage": null,
            "finish_reason": "stop",
        });

        assert!(
            video_prompt_optimization_checkpoint_output(
                &checkpoint["parsed_output"],
                checkpoint["response_content"].as_str().unwrap(),
                "call",
            )
            .is_err()
        );
    }
}

// 章节视频提示词优化类型合同（无 DB、无 Host）。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VideoPromptOptimizationKind {
    ProviderVideo,
    ChatVideo,
    Frame,
}

fn video_prompt_optimization_kind(
    prompt: &ChapterVideoPromptRecord,
) -> Result<VideoPromptOptimizationKind, AppError> {
    let workflow_mode = prompt.workflow_mode.as_str();
    if !matches!(
        workflow_mode,
        chapter_video_prompt::WORKFLOW_MODE_SHARED_SEGMENT_PLAN
            | chapter_video_prompt::WORKFLOW_MODE_BOUNDARY_FRAMES
            | chapter_video_prompt::WORKFLOW_MODE_FIRST_FRAME_CHAIN
            | chapter_video_prompt::WORKFLOW_MODE_CHAT_VIDEO
            | chapter_video_prompt::WORKFLOW_MODE_STORYBOARD
    ) {
        return Err(AppError::InvalidArgument(format!(
            "章节视频提示词 #{} workflow_mode 无效: {workflow_mode}",
            prompt.id
        )));
    }
    let prompt_type = prompt.prompt_type.as_str();
    let pair_is_valid = expected_contract_version(workflow_mode, prompt_type).is_some();
    let uses_prompt_output_language = prompt_type_uses_prompt_output_language(prompt_type);
    match (prompt_type, workflow_mode) {
        (chapter_video_prompt::PROMPT_TYPE_FRAME_SEGMENT_PLAN, _) => {
            Err(AppError::InvalidArgument(format!(
                "视频片段规划 #{} 不是可优化的画面或视频提示词",
                prompt.id
            )))
        }
        (chapter_video_prompt::PROMPT_TYPE_VIDEO, _) if !pair_is_valid => {
            Err(AppError::InvalidArgument(format!(
                "视频提示词 #{} 的类型 {} 与 workflow_mode {} 不匹配",
                prompt.id, prompt_type, workflow_mode
            )))
        }
        (
            chapter_video_prompt::PROMPT_TYPE_VIDEO,
            chapter_video_prompt::WORKFLOW_MODE_CHAT_VIDEO,
        ) => Ok(VideoPromptOptimizationKind::ChatVideo),
        (chapter_video_prompt::PROMPT_TYPE_VIDEO, _) => {
            Ok(VideoPromptOptimizationKind::ProviderVideo)
        }
        _ if uses_prompt_output_language && pair_is_valid => Ok(VideoPromptOptimizationKind::Frame),
        (prompt_type, _) if uses_prompt_output_language => Err(AppError::InvalidArgument(format!(
            "视频提示词 #{} 的类型 {} 与 workflow_mode {} 不匹配",
            prompt.id, prompt_type, workflow_mode
        ))),
        (prompt_type, _) => Err(AppError::InvalidArgument(format!(
            "视频提示词 #{} 不支持优化：prompt_type={}，workflow_mode={}",
            prompt.id, prompt_type, workflow_mode
        ))),
    }
}
