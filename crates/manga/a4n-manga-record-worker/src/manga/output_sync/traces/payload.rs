use a4n_db::generation::{
    GenerationRunCheckpointContext, generation_checkpoint_fingerprint_sha256,
};
use a4n_db::manga::MANGA_PAGE_PROMPT_TYPE;
use a4n_domain::generation::{GenerationRunTraceTarget, RecordCompletedGenerationRunInput};
use a4n_domain::manga::MangaPagePromptRecord;
use a4n_error::AppError;
use serde_json::json;

use super::super::super::layout_rules::{manga_page_generation_layout, manga_page_pipeline_layout};
use super::super::super::pipeline::prompt::MangaPromptGenerationTrace;
use super::contracts::MangaPageGenerationTraceRecord;

pub(super) fn build_manga_page_generation_trace_record(
    row: &MangaPagePromptRecord,
    trace: &MangaPromptGenerationTrace,
) -> Result<MangaPageGenerationTraceRecord, AppError> {
    let (source, reference_bindings, reference_requirements, system_reference_images) = if row
        .layout
        .as_ref()
        .and_then(|layout| layout.get("schema_version"))
        .and_then(serde_json::Value::as_str)
        == Some("manga_page_generation_v4")
    {
        let layout = manga_page_pipeline_layout(row).map_err(AppError::InvalidArgument)?;
        (
            layout.source,
            layout.reference_bindings,
            layout
                .pipeline
                .reference_discovery
                .as_ref()
                .map_or_else(Vec::new, |discovery| discovery.requirements.clone()),
            layout
                .pipeline
                .reference_discovery
                .map_or_else(Vec::new, |discovery| discovery.references),
        )
    } else {
        let layout = manga_page_generation_layout(row).map_err(AppError::InvalidArgument)?;
        (
            layout.source,
            layout.reference_bindings,
            Vec::new(),
            Vec::new(),
        )
    };
    let source_refs_json = Some(json!({ "source": source }));
    let media_refs_json = Some(json!({
        "reference_requirements": reference_requirements,
        "system_reference_images": system_reference_images,
        "reference_bindings": reference_bindings,
    }));
    let input_fingerprint_json = trace.input_fingerprint_json.clone();
    let input_fingerprint_sha256 =
        generation_checkpoint_fingerprint_sha256(&input_fingerprint_json)?;
    let mut request = input_fingerprint_json
        .get("request")
        .cloned()
        .ok_or_else(|| AppError::InvalidArgument("漫画生成追踪缺少模型请求".into()))?;
    let trace_context = request
        .get_mut("trace_context")
        .and_then(serde_json::Value::as_object_mut)
        .ok_or_else(|| AppError::InvalidArgument("漫画生成追踪缺少请求上下文".into()))?;
    trace_context.insert(
        "input_fingerprint_sha256".into(),
        json!(input_fingerprint_sha256),
    );
    let messages = request
        .get("messages")
        .filter(|value| value.is_array())
        .cloned()
        .ok_or_else(|| AppError::InvalidArgument("漫画生成追踪缺少模型消息".into()))?;
    let output_json = json!({
        "chapter_manga_prompt_id": row.id,
        "chapter_id": row.chapter_id,
        "page_number": row.page_number,
        "image_prompt": row.image_prompt.clone(),
        "dialogue_text": row.dialogue_text.clone(),
        "characters_in_frame": row.characters_in_frame.clone(),
        "layout": row.layout.clone(),
        "status": row.status.clone(),
    });
    let artifact_refs_json = json!({
        "targets": [{
            "target_kind": MANGA_PAGE_PROMPT_TYPE,
            "target_table": "chapter_manga_prompt",
            "target_id": row.id,
        }],
    });

    Ok(MangaPageGenerationTraceRecord {
        run: RecordCompletedGenerationRunInput {
            project_id: row.project_id,
            workflow: "manga_prompt_generation".to_string(),
            step_key: trace.prompt_name.clone(),
            title: "漫画页面提示词生成".to_string(),
            model_kind: "llm".to_string(),
            provider: None,
            model: None,
            prompt_template_names_json: Some(json!([trace.prompt_name])),
            prompt_template_hashes_json: None,
            rendered_messages_json: Some(messages),
            rendered_prompts_json: None,
            input_variables_json: None,
            source_refs_json: source_refs_json.clone(),
            media_refs_json: media_refs_json.clone(),
            request_json: Some(request),
            response_summary_json: Some(json!({
                "chapter_manga_prompt_id": row.id,
                "page_number": row.page_number,
                "output": trace.response_text.clone(),
                "llm_usage": trace.usage.clone(),
            })),
            targets: vec![GenerationRunTraceTarget {
                target_kind: MANGA_PAGE_PROMPT_TYPE.to_string(),
                target_table: "chapter_manga_prompt".to_string(),
                target_id: row.id,
            }],
        },
        checkpoint: GenerationRunCheckpointContext {
            workflow_run_id: Some(trace.workflow_run_id),
            call_key: Some(trace.call_key.clone()),
            input_fingerprint_sha256: Some(input_fingerprint_sha256),
            input_fingerprint_json: Some(input_fingerprint_json),
            raw_response_json: Some(json!({
                "text": trace.response_text,
                "usage": trace.usage,
            })),
            parsed_output_json: Some(output_json),
            validation_json: None,
            artifact_refs_json: Some(artifact_refs_json),
            attempt: None,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn trace_accepts_page_layout_before_storyboard_is_generated() {
        let now = chrono::Utc::now().naive_utc();
        let row = MangaPagePromptRecord {
            id: 11,
            chapter_id: 22,
            project_id: 33,
            prompt_type: MANGA_PAGE_PROMPT_TYPE.to_string(),
            page_number: 1,
            image_prompt: String::new(),
            dialogue_text: None,
            characters_in_frame: None,
            layout: Some(json!({
                "schema_version": "manga_page_generation_v4",
                "page_id": "page-0001",
                "page_number": 1,
                "page_plan_ref": null,
                "pipeline": {
                    "schema_version": "manga_page_pipeline_state_v1",
                    "page_id": "page-0001",
                    "status": "pending",
                    "stage": "storyboard",
                    "attempt": 1,
                    "source_fingerprint": "content-sha256",
                    "stage_fingerprints": {},
                    "page_content": {
                        "summary": "本页内容",
                        "source_span_ids": [],
                        "beat_refs": [{"unit_id": "unit-1", "beat_id": "beat-1"}],
                        "action": "角色抬头",
                        "reaction": null,
                        "dialogue_intent": null,
                        "entry_state": "平静",
                        "exit_state": "紧张"
                    },
                    "page_adaptation": {
                        "visual_intent": "表现角色的迟疑",
                        "continuity_requirements": [],
                        "retained_details": [],
                        "omitted_details": [],
                        "beat_refs": [{"unit_id": "unit-1", "beat_id": "beat-1"}]
                    },
                    "storyboard": null,
                    "drawing_prompt": null,
                    "image": null,
                    "error": null
                },
                "reference_bindings": [],
                "prompt_fingerprint": {},
                "source": {
                    "root_project_id": 33,
                    "source_chapter_id": 22,
                    "source_snapshot_id": null,
                    "source_snapshot_chapter_id": null,
                    "source_revision_key": "live:22:content-sha256",
                    "content_sha256": "content-sha256",
                    "adaptation_plan_id": 3,
                    "adaptation_plan_revision": 1,
                    "adaptation_plan_sha256": "plan-sha256"
                }
            })),
            generated_image_id: None,
            status: "pending".to_string(),
            created_at: now,
            updated_at: now,
        };
        let trace = MangaPromptGenerationTrace {
            restored_from_checkpoint: false,
            prompt_name: "manga_page_adaptation_plan".to_string(),
            response_text: "{}".to_string(),
            workflow_run_id: 44,
            call_key: "manga-page-1-adaptation".to_string(),
            input_fingerprint_json: json!({
                "request": {
                    "trace_context": {"input_fingerprint_sha256": null, "workflow_run_id": 44},
                    "messages": [{"role": "user", "content": "原文"}],
                },
            }),
            usage: None,
        };

        let record = build_manga_page_generation_trace_record(&row, &trace).unwrap();

        let request = record.run.request_json.as_ref().unwrap();
        assert_eq!(
            record.run.rendered_messages_json.as_ref(),
            Some(&request["messages"])
        );
        assert_eq!(
            request["trace_context"]["input_fingerprint_sha256"].as_str(),
            record.checkpoint.input_fingerprint_sha256.as_deref(),
        );
        assert!(
            record.checkpoint.input_fingerprint_json.as_ref().unwrap()["request"]["trace_context"]
                ["input_fingerprint_sha256"]
                .is_null()
        );
        assert_eq!(
            record.run.source_refs_json.as_ref().unwrap()["source"]["adaptation_plan_id"],
            3
        );
        assert_eq!(
            record.run.media_refs_json.as_ref().unwrap()["reference_bindings"],
            json!([])
        );
    }
}
