use a4n_error::AppError;
use a4n_llm_provider_contract::provider::ChatRequest;
use serde::{Serialize, de::DeserializeOwned};
use tokio_util::sync::CancellationToken;

use crate::{
    OrchestratorContext,
    structured_llm::{
        StructuredLlmProgress, ensure_checkpoint_parsed_output_matches, parse_strict_json_response,
    },
    workflow::{llm_call_checkpoint_fingerprint_sha256, workflow_checkpoint_contract_app_error},
};

use super::contracts::{
    ShootingScriptProgressReporter, ShootingScriptStageResult, ShootingScriptStreamReporter,
};
use crate::source_markers::SourceMarkerMap;

mod persistence;
mod raw_call;

use crate::structured_llm::UNVALIDATED_OUTPUT_ARTIFACT as RAW_RESPONSE_ONLY_ARTIFACT;

impl OrchestratorContext {
    pub(super) async fn run_shooting_script_stage<T>(
        &self,
        workflow_run_id: i64,
        step_key: &str,
        step_order: i32,
        mut request: ChatRequest,
        label: &str,
        structured_progress: StructuredLlmProgress,
        progress_total: u32,
        progress: ShootingScriptProgressReporter<'_>,
        stream_reporter: ShootingScriptStreamReporter<'_>,
        cancel_token: &CancellationToken,
        source_markers: Option<&SourceMarkerMap>,
        validate_output: impl Fn(&T) -> Result<(), AppError>,
    ) -> Result<ShootingScriptStageResult<T>, AppError>
    where
        T: Serialize + DeserializeOwned,
    {
        self.ensure_shooting_script_running(workflow_run_id).await?;
        let fingerprint_json = a4n_llm_trace::context_aware_chat_request_trace_json(&request)?;
        let fingerprint_sha256 = llm_call_checkpoint_fingerprint_sha256(&fingerprint_json)
            .map_err(workflow_checkpoint_contract_app_error)?;
        if let Some(trace) = request.trace_context.as_mut() {
            trace.input_fingerprint_sha256 = Some(fingerprint_sha256);
        }
        let mut raw = self
            .run_or_restore_raw_shooting_call(
                workflow_run_id,
                step_key,
                step_order,
                &fingerprint_json,
                request.clone(),
                label,
                structured_progress,
                progress_total,
                progress,
                stream_reporter,
                cancel_token,
            )
            .await?;
        let restored = raw.restored;
        let response_only_checkpoint = raw.response_only_checkpoint;
        let parse = |content: &str| {
            parse_shooting_script_output::<T>(content, label, raw.upgraded_contract, source_markers)
                .and_then(|output| {
                    validate_output(&output)?;
                    if let Some(saved) = raw
                        .restored_parsed_output
                        .as_ref()
                        .filter(|_| !response_only_checkpoint)
                    {
                        ensure_checkpoint_parsed_output_matches(
                            saved,
                            &serde_json::to_value(&output)?,
                            &format!("分镜脚本 {step_key}"),
                        )?;
                    }
                    Ok(output)
                })
        };
        let output = if raw.restored {
            if response_only_checkpoint {
                request
                    .business_output_content(&raw.response_content)
                    .and_then(|content| parse(&content))
            } else {
                parse(&raw.response_content)
            }
        } else {
            let initial = a4n_llm_provider_contract::provider::ChatResponse {
                message: a4n_llm_provider_contract::provider::ChatMessage::assistant(
                    &raw.response_content,
                ),
                usage: raw.usage.clone().map(serde_json::from_value).transpose()?,
                finish_reason: raw.finish_reason.clone(),
                reasoning_content: None,
            };
            self.validate_llm_response(&request, initial, label, Some(cancel_token), parse)
                .await
                .map(|(response, output)| {
                    raw.response_content = response.message.content;
                    raw.usage = response.usage.map(serde_json::to_value).transpose()?;
                    raw.finish_reason = response.finish_reason;
                    Ok(output)
                })
                .and_then(|result| result)
        };
        let output = self
            .validate_llm_call_output(workflow_run_id, step_key, &fingerprint_json, output)
            .await?;
        if !restored || response_only_checkpoint {
            self.persist_parsed_shooting_call(
                workflow_run_id,
                step_key,
                step_order,
                fingerprint_json,
                &raw.response_content,
                &output,
                raw.usage,
                raw.finish_reason,
            )
            .await?;
        }
        Ok(ShootingScriptStageResult { output, restored })
    }
}

fn parse_shooting_script_output<T>(
    raw: &str,
    label: &str,
    upgraded_contract: bool,
    source_markers: Option<&SourceMarkerMap>,
) -> Result<T, AppError>
where
    T: DeserializeOwned,
{
    if !upgraded_contract && source_markers.is_none() {
        return parse_strict_json_response(raw, label);
    }
    let mut value = parse_strict_json_response(raw, label)?;
    if let Some(source_markers) = source_markers {
        value = source_markers.decode_output(&value)?;
    }
    if upgraded_contract {
        a4n_domain::shooting_script::compat::HashUpgrades::default()
            .upgrade_embedded(&mut value)
            .map_err(AppError::InvalidArgument)?;
    }
    serde_json::from_value(value).map_err(AppError::Serialization)
}

#[cfg(test)]
mod tests {
    use a4n_domain::shooting_script::ShootingTransitionContractV1;
    use serde::Deserialize;
    use serde_json::json;

    use super::parse_shooting_script_output;

    #[derive(Debug, Deserialize)]
    struct TransitionResponse {
        transition_contracts: Vec<ShootingTransitionContractV1>,
    }

    #[test]
    fn preserves_the_sound_description_without_coercion() {
        let response = r#"{
            "transition_contracts": [{
                "to_narrative_unit_index": 2,
                "transition_type": "sound_bridge",
                "preserved_action": null,
                "preserved_sound": "钟声延续；脚步声渐弱",
                "preserved_knowledge": [],
                "required_cut_point": null
            }]
        }"#;

        let parsed = parse_shooting_script_output::<TransitionResponse>(
            response,
            "拍摄设计镜头",
            false,
            None,
        )
        .expect("a valid sound description is preserved");

        assert_eq!(
            parsed.transition_contracts[0].preserved_sound.as_deref(),
            Some("钟声延续；脚步声渐弱")
        );
    }

    #[test]
    fn rejects_sound_arrays_instead_of_changing_the_model_response() {
        for sound in [json!(["钟声", "脚步声"]), json!([]), json!([null])] {
            let response = json!({"transition_contracts":[{
            "to_narrative_unit_index":2,
            "transition_type":"sound_bridge",
            "preserved_action":null,
            "preserved_sound":sound,
            "preserved_knowledge":[],
            "required_cut_point":null
            }]})
            .to_string();

            let error = parse_shooting_script_output::<TransitionResponse>(
                &response,
                "拍摄设计镜头",
                false,
                None,
            )
            .expect_err("arrays violate the sound string contract");

            assert!(error.to_string().contains("expected a string"));
        }
    }
}
