use a4n_api_contract::manga::{
    MangaPagePromptSummary, MangaPromptOptimizationDraft, OptimizeMangaPromptInput,
    OptimizedMangaPromptFields, manga_prompt_optimization_call_key,
};
use a4n_db::workflow;
use a4n_domain::{
    llm::parse_strict_json_response, manga::MangaPagePromptRecord, project::required_text,
};
use a4n_error::AppError;
use a4n_worker_contract::{WorkerError, WorkerFailure};
use a4n_worker_db_adapter::map_database_error;
use a4n_worker_runtime::callback_failure;
use serde_json::{Value, json};

use crate::{
    WorkerState, artifact_writes::write_drawing_prompt, pipeline_session::MangaHost,
    records::prompt_summary,
};

const OPERATION: &str = "优化整页漫画提示词";

impl WorkerState {
    pub(super) async fn optimize_prompt(
        &self,
        user_id: i64,
        project_scope: Option<i64>,
        input: OptimizeMangaPromptInput,
        host: &MangaHost,
    ) -> Result<MangaPagePromptSummary, WorkerError> {
        let instruction = required_text(&input.instruction, "优化要求")
            .map_err(WorkerFailure::invalid_request)?;
        let (tx, prompt, _) = self
            .begin_page_artifact_edit(
                user_id,
                project_scope,
                input.prompt_id,
                &input.expected_updated_at,
                OPERATION,
            )
            .await?;
        tx.commit().await.map_err(map_database_error)?;
        let image_prompt = self
            .optimization_output(host, &prompt, instruction)
            .await
            .map_err(callback_failure)?;
        let (tx, current, source) = self
            .begin_page_artifact_edit(
                user_id,
                Some(prompt.project_id),
                prompt.id,
                &input.expected_updated_at,
                OPERATION,
            )
            .await?;
        if (current.chapter_id, current.page_number) != (prompt.chapter_id, prompt.page_number) {
            return Err(
                WorkerFailure::invalid_request("漫画提示词归属发生变化，请刷新后重试").into(),
            );
        }
        let updated = write_drawing_prompt(
            &tx,
            &current,
            &image_prompt,
            input.expected_updated_at,
            &source,
        )
        .await?;
        let summary = prompt_summary(&tx, &updated).await?;
        tx.commit().await.map_err(map_database_error)?;
        Ok(summary)
    }

    async fn optimization_output(
        &self,
        host: &MangaHost,
        prompt: &MangaPagePromptRecord,
        instruction: &str,
    ) -> Result<String, AppError> {
        let (run_id, fingerprint, pending) = host
            .prepare_optimization(optimization_draft(prompt, instruction)?)
            .await?;
        let call_key = manga_prompt_optimization_call_key(prompt.id);
        let restored: Result<Option<String>, AppError> = async {
            let Some(checkpoint) = workflow::load_completed_llm_call_checkpoint(
                &self.database,
                run_id,
                &call_key,
                &fingerprint,
            )
            .await?
            else {
                return Ok(None);
            };
            let parsed = parse_optimized_prompt(&checkpoint.response_content).and_then(|text| {
                a4n_workflow_core::ensure_checkpoint_parsed_output_matches(
                    &checkpoint.parsed_output,
                    &Value::String(text.clone()),
                    &call_key,
                )?;
                Ok(text)
            });
            workflow::validate_llm_call_output(
                self.database.executor(),
                run_id,
                &call_key,
                &fingerprint,
                parsed,
            )
            .await
            .map(Some)
        }
        .await;
        let mut optimized = None;
        pending
            .complete(
                matches!(&restored, Ok(None)),
                |raw| {
                    let text = parse_optimized_prompt(raw)?;
                    let output = Value::String(text.clone());
                    optimized = Some(text);
                    Ok(output)
                },
                |_| {},
            )
            .await?;
        restored?
            .or(optimized)
            .ok_or_else(|| AppError::ConfigError("漫画优化调用缺少已校验提示词".into()))
    }
}

fn optimization_draft(
    prompt: &MangaPagePromptRecord,
    instruction: &str,
) -> Result<MangaPromptOptimizationDraft, AppError> {
    let payload = serde_json::to_string_pretty(&json!({
        "current_prompt": {
            "prompt_id": prompt.id,
            "page_number": prompt.page_number,
            "dialogue_text": prompt.dialogue_text,
            "image_prompt": prompt.image_prompt,
        },
        "instruction": instruction,
        "output_contract": {
            "format": "json_object",
            "required_fields": ["image_prompt"],
            "field_rules": {"image_prompt": "优化后的整页漫画绘图提示词，不能为空"},
        },
    }))?;
    Ok(MangaPromptOptimizationDraft {
        project_id: prompt.project_id,
        chapter_id: prompt.chapter_id,
        prompt_id: prompt.id,
        payload,
    })
}

fn parse_optimized_prompt(raw: &str) -> Result<String, AppError> {
    let parsed = parse_strict_json_response::<OptimizedMangaPromptFields>(raw, "漫画提示词优化")?;
    required_text(&parsed.image_prompt, "优化结果 image_prompt")
        .map(str::to_string)
        .map_err(AppError::InvalidArgument)
}

#[cfg(test)]
#[test]
fn output_validates_only_the_drawing_prompt() {
    assert_eq!(
        parse_optimized_prompt(r#"{"image_prompt":" 整页画面 "}"#).unwrap(),
        "整页画面"
    );
    assert!(parse_optimized_prompt(r#"{"image_prompt":" "}"#).is_err());
    assert!(
        parse_optimized_prompt(r#"{"image_prompt":"整页画面","legacy_notes":"旧字段"}"#).is_err()
    );
}
