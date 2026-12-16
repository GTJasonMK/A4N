use a4n_db::workflow::CompletedLlmCallCheckpointInput;
use a4n_error::AppError;
use a4n_llm_provider_contract::{ChatMessage, ChatRequest};
use serde_json::{Value, json};

pub(crate) fn prepare_custom_output_checkpoint(
    input: &mut CompletedLlmCallCheckpointInput,
) -> Result<(), AppError> {
    let response_content = &mut input.checkpoint.response_content;
    let artifacts_json = &mut input.checkpoint.artifacts_json;
    if artifacts_json
        .as_ref()
        .and_then(|value| value.get(super::UNVALIDATED_OUTPUT_ARTIFACT))
        == Some(&Value::Bool(true))
    {
        return Ok(());
    }
    let request = request_from_fingerprint(&input.input_fingerprint_json)?;
    let existing = artifacts_json
        .as_ref()
        .and_then(|value| value.get("custom_output"))
        .cloned();
    let record = if let Some(record) = existing {
        let business = record.get("business_output").ok_or_else(|| {
            AppError::InvalidArgument("自定义输出断点缺少 business_output".into())
        })?;
        let current = a4n_domain::json_contract::parse_strict_json_value(response_content)?;
        if current != *business && record.get("model_output") != Some(&current) {
            return Err(AppError::InvalidArgument(
                "自定义输出断点的原始结果与映射结果不一致".into(),
            ));
        }
        if let Some(request) = &request {
            let expected = request.custom_output_record(model_response_content(&record)?)?;
            if expected.as_ref() != Some(&record) {
                return Err(AppError::InvalidArgument(
                    "自定义输出断点的合同或结果与当前请求不一致".into(),
                ));
            }
        } else {
            validate_record(&record)?;
        }
        Some(record)
    } else {
        request
            .as_ref()
            .map(|request| request.custom_output_record(response_content))
            .transpose()?
            .flatten()
    };
    if let Some(request) = &request {
        let raw = record
            .as_ref()
            .map(model_response_content)
            .transpose()?
            .unwrap_or(response_content);
        if let Some(document) = request.content_document(raw)? {
            artifacts_json
                .get_or_insert_with(|| json!({}))
                .as_object_mut()
                .ok_or_else(|| AppError::InvalidArgument("LLM 断点 artifacts 必须为对象".into()))?
                .insert("content_document".into(), serde_json::to_value(document)?);
        }
    }
    let Some(record) = record else {
        return Ok(());
    };
    *response_content = record["business_output"].to_string();
    let artifacts = artifacts_json.get_or_insert_with(|| json!({}));
    let object = artifacts
        .as_object_mut()
        .ok_or_else(|| AppError::InvalidArgument("LLM 断点 artifacts 必须为对象".into()))?;
    object.insert("custom_output".into(), record);
    Ok(())
}

fn request_from_fingerprint(fingerprint: &Value) -> Result<Option<ChatRequest>, AppError> {
    let messages = match (
        fingerprint.pointer("/request/messages"),
        fingerprint.get("messages"),
    ) {
        (Some(messages), None) | (None, Some(messages)) => Some(messages),
        (None, None) => None,
        (Some(_), Some(_)) => {
            return Err(AppError::InvalidArgument(
                "LLM 断点指纹包含重复的请求 messages".into(),
            ));
        }
    };
    let metadata = fingerprint.get("request").unwrap_or(fingerprint);
    if ["prompt_definition", "protected_output_contract"]
        .iter()
        .all(|key| metadata.get(key).is_none_or(Value::is_null))
    {
        return Ok(None);
    }
    let messages = messages.ok_or_else(|| {
        AppError::InvalidArgument("LLM 断点声明了请求元数据但缺少 messages".into())
    })?;
    let messages: Vec<ChatMessage> = serde_json::from_value(messages.clone())?;
    let mut request = ChatRequest::new(messages, None, None);
    request.prompt_definition = metadata
        .get("prompt_definition")
        .filter(|value| !value.is_null())
        .map(|value| serde_json::from_value(value.clone()))
        .transpose()?;
    request.protected_output_contract = metadata
        .get("protected_output_contract")
        .filter(|value| !value.is_null())
        .cloned();
    Ok(Some(request))
}

fn model_response_content(record: &Value) -> Result<&str, AppError> {
    record["model_response_content"]
        .as_str()
        .ok_or_else(|| AppError::InvalidArgument("自定义输出缺少原始响应".into()))
}

fn validate_record(record: &Value) -> Result<(), AppError> {
    if a4n_domain::json_contract::parse_strict_json_value(model_response_content(record)?)?
        != record["model_output"]
    {
        return Err(AppError::InvalidArgument(
            "自定义输出的原始 JSON 与保存结果不一致".into(),
        ));
    }
    let contract: a4n_domain::json_contract::CustomOutputContract =
        serde_json::from_value(json!({
            "schema":record["contract"]["schema"], "projection":record["contract"]["projection"],
        }))?;
    let mapped = contract
        .project(&record["model_output"])
        .map_err(AppError::InvalidArgument)?;
    if mapped != record["business_output"] {
        return Err(AppError::InvalidArgument(
            "自定义输出断点的映射结果已变化".into(),
        ));
    }
    a4n_domain::json_contract::OutputSchemaValidator::new(&record["contract"]["business_schema"])
        .map_err(AppError::ConfigError)?
        .validate(&mapped)
        .map_err(AppError::InvalidArgument)?;
    Ok(())
}

pub(crate) fn attach_model_output_artifacts(
    request: &ChatRequest,
    response: &str,
    artifacts: &mut Option<Value>,
) -> Result<(), AppError> {
    let record = request.custom_output_record(response)?;
    let document = request.content_document(response)?;
    if record.is_none() && document.is_none() {
        return Ok(());
    }
    let object = artifacts
        .get_or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| AppError::InvalidArgument("LLM 断点 artifacts 必须为对象".into()))?;
    if let Some(record) = record {
        object.insert("custom_output".into(), record);
    }
    if let Some(document) = document {
        object.insert("content_document".into(), serde_json::to_value(document)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use a4n_db::workflow::CompletedLlmCallCheckpoint;

    #[test]
    fn checkpoints_preserve_custom_data_and_restore_the_business_response_without_remapping() {
        let contract: a4n_domain::json_contract::CustomOutputContract = serde_json::from_value(json!({
            "schema":{"type":"object","required":["payload","note"],"properties":{"payload":{"type":"object"},"note":{"type":"string"}}},
            "projection":{"kind":"path","path":"/payload"}
        })).unwrap();
        let mut definition = a4n_domain::prompt::PromptDefinition::text("处理来源资料".into());
        definition.output_contract = Some(contract);
        let request = ChatRequest::from_prompt_definition(definition, "source".into(), Vec::new(), None, None).unwrap()
            .with_json_schema_response_format("fixture", json!({"type":"object","required":["id"],"properties":{"id":{"type":"integer"}},"additionalProperties":false}), false).unwrap();
        let mut input = CompletedLlmCallCheckpointInput {
            workflow_run_id: 1,
            call_key: "fixture".into(),
            call_order: 1,
            input_fingerprint_json: json!({"request":request.snapshot_value().unwrap()}),
            checkpoint: CompletedLlmCallCheckpoint {
                parsed_output: json!({"id":1}),
                response_content: r#"{"payload":{"id":1},"note":"完整保留"}"#.into(),
                usage: None,
                finish_reason: Some("stop".into()),
                artifacts_json: Some(json!({"existing":"kept"})),
            },
        };
        let mut root_input = input.clone();
        root_input.input_fingerprint_json = request.snapshot_value().unwrap();
        prepare_custom_output_checkpoint(&mut input).unwrap();
        prepare_custom_output_checkpoint(&mut root_input).unwrap();
        assert_eq!(
            root_input.checkpoint.response_content,
            input.checkpoint.response_content
        );
        assert_eq!(
            root_input.checkpoint.artifacts_json,
            input.checkpoint.artifacts_json
        );
        root_input.checkpoint.artifacts_json = None;
        root_input.input_fingerprint_json["request"] = request.snapshot_value().unwrap();
        assert!(prepare_custom_output_checkpoint(&mut root_input).is_err());
        assert_eq!(
            serde_json::from_str::<Value>(&input.checkpoint.response_content).unwrap(),
            json!({"id":1})
        );
        let artifacts = input.checkpoint.artifacts_json.clone().unwrap();
        let mut messages_only = input.clone();
        messages_only.input_fingerprint_json = json!({"messages":request.messages});
        prepare_custom_output_checkpoint(&mut messages_only).unwrap();
        assert_eq!(
            messages_only.checkpoint.artifacts_json.as_ref(),
            Some(&artifacts)
        );
        messages_only.input_fingerprint_json =
            json!({"protected_output_contract":request.protected_output_contract});
        assert!(prepare_custom_output_checkpoint(&mut messages_only).is_err());
        assert_eq!(artifacts["existing"], "kept");
        assert_eq!(
            artifacts["custom_output"]["model_output"]["note"],
            "完整保留"
        );
        let mut detached_with_document = input.clone();
        detached_with_document.input_fingerprint_json = json!({"shot_id":"shot-2"});
        attach_model_output_artifacts(
            &request,
            r#"{"payload":{"id":1},"note":"完整保留"}"#,
            &mut detached_with_document.checkpoint.artifacts_json,
        )
        .unwrap();
        prepare_custom_output_checkpoint(&mut detached_with_document).unwrap();
        let document: a4n_domain::content::ContentDocument = serde_json::from_value(
            detached_with_document
                .checkpoint
                .artifacts_json
                .as_ref()
                .unwrap()["content_document"]
                .clone(),
        )
        .unwrap();
        assert_eq!(document.schema.producer, "fixture");
        assert_eq!(document.data, json!({"payload":{"id":1},"note":"完整保留"}));
        prepare_custom_output_checkpoint(&mut input).unwrap();
        assert_eq!(input.checkpoint.artifacts_json.as_ref(), Some(&artifacts));
        let mut detached = input.clone();
        detached.input_fingerprint_json = json!({"source":"video"});
        prepare_custom_output_checkpoint(&mut detached).unwrap();
        assert_eq!(
            detached.checkpoint.artifacts_json.as_ref(),
            Some(&artifacts)
        );
        detached.checkpoint.artifacts_json.as_mut().unwrap()["custom_output"]["model_output"]["note"] =
            json!("changed");
        assert!(prepare_custom_output_checkpoint(&mut detached).is_err());
        input.checkpoint.artifacts_json.as_mut().unwrap()["custom_output"]["contract"]["name"] =
            json!("another-call");
        assert!(prepare_custom_output_checkpoint(&mut input).is_err());
        input.checkpoint.artifacts_json = Some(artifacts.clone());
        input.checkpoint.artifacts_json.as_mut().unwrap()["custom_output"]["business_output"]["id"] =
            json!(2);
        assert!(prepare_custom_output_checkpoint(&mut input).is_err());
        input.checkpoint.response_content = "尚未通过校验的原始响应".into();
        input.checkpoint.artifacts_json =
            Some(json!({(super::super::UNVALIDATED_OUTPUT_ARTIFACT):true}));
        prepare_custom_output_checkpoint(&mut input).unwrap();
        assert_eq!(input.checkpoint.response_content, "尚未通过校验的原始响应");
    }
}
