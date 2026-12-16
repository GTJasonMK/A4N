use a4n_agent_runtime::AgentChatStream;
use a4n_error::AppError;
use a4n_llm_provider_contract::ChatChunk;
use bytes::BytesMut;
use futures::stream;
use http_body_util::BodyExt;
use hyper::body::Incoming;
use serde_json::Value;

struct ChatSseState {
    body: Incoming,
    buffer: BytesMut,
    finished: bool,
}

pub(super) fn chat_sse_stream(body: Incoming) -> AgentChatStream {
    Box::pin(stream::unfold(
        ChatSseState {
            body,
            buffer: BytesMut::new(),
            finished: false,
        },
        |mut state| async move {
            loop {
                if let Some(frame) = next_frame(&mut state.buffer, state.finished) {
                    if let Some(item) = parse_event(&frame) {
                        return Some((item, state));
                    }
                    continue;
                }
                if state.finished {
                    return None;
                }
                match state.body.frame().await {
                    Some(Ok(frame)) => {
                        if let Ok(bytes) = frame.into_data() {
                            state.buffer.extend_from_slice(&bytes);
                        }
                    }
                    None => state.finished = true,
                    Some(Err(error)) => {
                        state.finished = true;
                        state.buffer.clear();
                        return Some((
                            Err(AppError::LlmError(format!(
                                "读取 Control Agent LLM 流失败: {error}"
                            ))),
                            state,
                        ));
                    }
                }
            }
        },
    ))
}

fn next_frame(buffer: &mut BytesMut, finished: bool) -> Option<BytesMut> {
    let length = buffer
        .windows(2)
        .position(|pair| pair == b"\n\n")
        .map(|end| end + 2)
        .or_else(|| (finished && !buffer.is_empty()).then_some(buffer.len()))?;
    Some(buffer.split_to(length))
}

fn parse_event(frame: &[u8]) -> Option<Result<ChatChunk, AppError>> {
    let raw = match std::str::from_utf8(frame) {
        Ok(raw) => raw,
        Err(error) => {
            return Some(Err(AppError::LlmError(format!(
                "Control Agent LLM 流不是有效 UTF-8: {error}"
            ))));
        }
    };
    let mut event_name = "message";
    let mut data = Vec::new();
    for line in raw.lines() {
        if let Some(value) = line.strip_prefix("event:") {
            event_name = value.trim();
        } else if let Some(value) = line.strip_prefix("data:") {
            data.push(value.trim_start());
        }
    }
    if data.is_empty() {
        return None;
    }
    let data = data.join("\n");
    if event_name == "error" {
        return Some(Err(AppError::LlmError(
            serde_json::from_str::<Value>(&data)
                .ok()
                .and_then(|value| {
                    value
                        .get("message")
                        .or_else(|| value.get("error"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or(data),
        )));
    }
    Some(
        serde_json::from_str(&data)
            .map_err(|error| AppError::LlmError(format!("Control Agent LLM 流数据无效: {error}"))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_frames_keep_split_utf8_and_skip_keep_alive() {
        let mut buffer =
            BytesMut::from(&b": keep-alive\n\nevent: error\ndata: {\"message\":\""[..]);
        buffer.extend_from_slice(&"流".as_bytes()[..1]);
        assert!(parse_event(&next_frame(&mut buffer, false).unwrap()).is_none());
        assert!(next_frame(&mut buffer, false).is_none());

        buffer.extend_from_slice(&"流".as_bytes()[1..]);
        buffer.extend_from_slice(b"\"}\n\n");
        let result = parse_event(&next_frame(&mut buffer, false).unwrap()).unwrap();
        assert!(matches!(result, Err(AppError::LlmError(message)) if message == "流"));
        assert!(buffer.is_empty());
    }
}
