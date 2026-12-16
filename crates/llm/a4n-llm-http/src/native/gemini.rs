use a4n_error::AppError;
use a4n_llm_provider_contract::{ChatChunk, ToolCall, UsageInfo};
use serde_json::{Value, json};

use super::{empty_chunk, required_string};
use crate::response::{optional_usize, required_usize};

pub(super) struct GeminiStream {
    prefix: String,
    calls: Vec<ToolCall>,
    finished: bool,
}

impl Default for GeminiStream {
    fn default() -> Self {
        Self {
            prefix: uuid::Uuid::new_v4().to_string(),
            calls: Vec::new(),
            finished: false,
        }
    }
}

impl GeminiStream {
    pub(super) fn parse_event(&mut self, event: &Value) -> Result<Vec<ChatChunk>, AppError> {
        if !event["promptFeedback"]["blockReason"].is_null() {
            return Err(AppError::LlmError(format!(
                "Gemini 拒绝请求: {}",
                event["promptFeedback"]
            )));
        }
        let mut chunks = Vec::new();
        if let Some(candidates) = event.get("candidates") {
            let candidates = candidates
                .as_array()
                .ok_or_else(|| AppError::LlmError("Gemini candidates 必须是数组".into()))?;
            if candidates.len() > 1 {
                return Err(AppError::LlmError("Gemini 返回了多个候选响应".into()));
            }
            if let Some(candidate) = candidates.first() {
                if self.finished {
                    return Err(AppError::LlmError("Gemini 终态后收到额外候选响应".into()));
                }
                if let Some(parts) = candidate.pointer("/content/parts") {
                    let parts = parts
                        .as_array()
                        .ok_or_else(|| AppError::LlmError("Gemini parts 必须是数组".into()))?;
                    for part in parts {
                        if let Some(text) = part.get("text") {
                            let text = text.as_str().ok_or_else(|| {
                                AppError::LlmError("Gemini text 必须是字符串".into())
                            })?;
                            let mut chunk = empty_chunk();
                            if part["thought"] == true {
                                chunk.reasoning_content = Some(text.into());
                            } else {
                                chunk.content = Some(text.into());
                            }
                            chunks.push(chunk);
                        }
                        if let Some(function) = part.get("functionCall") {
                            let args = match function.get("args") {
                                Some(Value::Object(args)) => Value::Object(args.clone()),
                                None => json!({}),
                                Some(_) => {
                                    return Err(AppError::LlmError(
                                        "Gemini functionCall.args 必须是对象".into(),
                                    ));
                                }
                            };
                            let id = function
                                .get("id")
                                .map(|id| required_string(id, "functionCall.id"))
                                .transpose()?;
                            let signature = part
                                .get("thoughtSignature")
                                .map(|value| required_string(value, "thoughtSignature"))
                                .transpose()?;
                            self.calls.push(ToolCall {
                                id: id.map(str::to_string).unwrap_or_else(|| format!("gemini-{}-{}", self.prefix, self.calls.len())),
                                name: required_string(&function["name"], "functionCall.name")?.into(),
                                arguments: args,
                                stream_index: None,
                                provider_metadata: (signature.is_some() || id.is_some()).then(|| json!({"gemini": {"thought_signature": signature, "id": id}})),
                            });
                        }
                    }
                }
                if let Some(finish) = candidate.get("finishReason") {
                    let finish = match finish.as_str() {
                        Some("STOP") if !self.calls.is_empty() => "tool_calls",
                        Some("STOP") => "stop",
                        Some("MAX_TOKENS") => "max_tokens",
                        _ => {
                            return Err(AppError::LlmError(format!(
                                "Gemini 生成未正常完成: {finish}"
                            )));
                        }
                    };
                    self.finished = true;
                    let mut chunk = empty_chunk();
                    chunk.finish_reason = Some(finish.into());
                    if finish == "tool_calls" {
                        chunk.tool_calls = Some(std::mem::take(&mut self.calls));
                    }
                    chunks.push(chunk);
                }
            }
        }
        if let Some(usage) = event.get("usageMetadata") {
            let prompt =
                required_usize(&usage["promptTokenCount"], "usageMetadata.promptTokenCount")?;
            let total = required_usize(&usage["totalTokenCount"], "usageMetadata.totalTokenCount")?;
            let completion = total.checked_sub(prompt).ok_or_else(|| {
                AppError::LlmError("Gemini totalTokenCount 小于 promptTokenCount".into())
            })?;
            let mut chunk = empty_chunk();
            chunk.usage = Some(
                UsageInfo {
                    prompt_tokens: prompt,
                    completion_tokens: completion,
                    total_tokens: total,
                    prompt_cache_hit_tokens: optional_usize(
                        usage.get("cachedContentTokenCount"),
                        "usageMetadata.cachedContentTokenCount",
                    )?,
                    prompt_cache_miss_tokens: None,
                    prompt_cache_write_tokens: None,
                }
                .normalize_cache_tokens()
                .map_err(AppError::LlmError)?,
            );
            chunks.push(chunk);
        }
        Ok(chunks)
    }
}
