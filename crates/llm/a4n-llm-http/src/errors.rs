use a4n_error::AppError;
#[cfg(test)]
use reqwest::Client;
use reqwest::header::CONTENT_ENCODING;
#[cfg(test)]
use std::collections::VecDeque;
use std::error::Error;
#[cfg(test)]
use std::sync::Mutex;
use std::time::Duration;

pub(super) const MIN_CONNECT_TIMEOUT_SECS: u64 = 10;
pub(super) const MAX_CONNECT_TIMEOUT_SECS: u64 = 60;
#[cfg(test)]
const HTTP_CLIENT_PROFILE_LIMIT: usize = 16;
#[cfg(test)]
static HTTP_CLIENTS: Mutex<VecDeque<((u64, u64), Client)>> = Mutex::new(VecDeque::new());

pub(super) fn internal_error(message: impl Into<String>) -> AppError {
    AppError::Internal(anyhow::anyhow!(message.into()))
}

pub(super) fn request_error(
    label: &str,
    error: reqwest::Error,
    timeout_secs: u64,
    connect_timeout_secs: u64,
    elapsed: Duration,
) -> AppError {
    if error.is_timeout() {
        let elapsed = elapsed_seconds_text(elapsed);
        if error.is_connect() {
            return AppError::Timeout(format!(
                "{label}连接超时（实际等待约 {elapsed}；连接超时配置为 {connect_timeout_secs} 秒，由 LLM 配置 timeout_secs={timeout_secs} 秒派生，上限 {MAX_CONNECT_TIMEOUT_SECS} 秒），请检查 LLM 服务地址、网络连通性、代理配置或本地模型服务是否可访问"
            ));
        }
        return AppError::Timeout(format!(
            "{label}等待响应超时（实际等待约 {elapsed}，LLM 配置 timeout_secs={timeout_secs} 秒；底层错误：{error}），请检查上游服务 deadline/代理超时，或增大 LLM 配置超时时间并降低本次生成的输出复杂度"
        ));
    }

    AppError::LlmError(format!("{label}请求失败: {}", error_chain(&error)))
}

pub(super) fn stream_read_error(
    error: &reqwest::Error,
    read_timeout_secs: u64,
    model: &str,
    received_bytes: usize,
    parsed_chunks: usize,
    elapsed: Duration,
    idle_elapsed: Duration,
) -> AppError {
    let context = format!(
        "model={model}, elapsed={}, data_idle={}, received_bytes={received_bytes}, parsed_chunks={parsed_chunks}",
        elapsed_seconds_text(elapsed),
        elapsed_seconds_text(idle_elapsed)
    );
    if error.is_timeout() {
        return AppError::Timeout(format!(
            "LLM 流式连接读取超时（{context}；客户端读取空闲超时配置为 {read_timeout_secs} 秒）。底层连接也可能在该配置期限前超时，请检查上游网关、代理和模型服务的连接或超时限制；底层错误：{}",
            error_chain(error)
        ));
    }

    let detail = error_chain(error);
    if error.is_decode() {
        return AppError::LlmError(format!(
            "LLM 流式响应体解码失败（{context}）：{detail}；上游模型服务或代理可能提前断开，或返回了不完整的压缩/chunked 响应"
        ));
    }

    AppError::LlmError(format!("LLM 流读取失败（{context}）：{detail}"))
}

fn error_chain(error: &dyn Error) -> String {
    let mut parts = vec![error.to_string()];
    let mut source = error.source();
    while let Some(error) = source {
        parts.push(error.to_string());
        source = error.source();
    }
    parts.join("；原因：")
}

pub(super) fn normalized_timeout_secs(timeout_secs: u64) -> u64 {
    timeout_secs.max(1)
}

pub(super) fn normalized_connect_timeout_secs(timeout_secs: u64) -> u64 {
    timeout_secs.clamp(MIN_CONNECT_TIMEOUT_SECS, MAX_CONNECT_TIMEOUT_SECS)
}

pub(super) fn elapsed_seconds_text(duration: Duration) -> String {
    let seconds = duration.as_secs_f64();
    if seconds < 1.0 {
        format!("{seconds:.2} 秒")
    } else {
        format!("{seconds:.1} 秒")
    }
}

#[cfg(test)]
pub(super) fn build_http_client(timeout_secs: u64, connect_timeout_secs: u64) -> Client {
    // Providers carry per-request credentials; only their transport is shared.
    // reqwest owns idle-read/connect timeouts on Client, so both identify a pool.
    let profile = (timeout_secs, connect_timeout_secs);
    if let Some((_, client)) = HTTP_CLIENTS
        .lock()
        .expect("HTTP client pool lock poisoned")
        .iter()
        .find(|(key, _)| *key == profile)
    {
        return client.clone();
    }

    // TLS trust-store loading must not block requests using an existing profile.
    let client = Client::builder()
        .connect_timeout(Duration::from_secs(connect_timeout_secs))
        .read_timeout(Duration::from_secs(timeout_secs))
        .build()
        .expect("创建 HTTP 客户端失败");
    let mut clients = HTTP_CLIENTS.lock().expect("HTTP client pool lock poisoned");
    if let Some((_, existing)) = clients.iter().find(|(key, _)| *key == profile) {
        return existing.clone();
    }
    if clients.len() == HTTP_CLIENT_PROFILE_LIMIT {
        clients.pop_front();
    }
    clients.push_back((profile, client.clone()));
    client
}

pub(super) fn response_meta(resp: &reqwest::Response) -> String {
    let encoding = resp
        .headers()
        .get(CONTENT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("none");
    let content_length = resp
        .content_length()
        .map(|value| value.to_string())
        .unwrap_or_else(|| "unknown".to_string());
    format!(
        "status={}, content_encoding={}, content_length={}",
        resp.status(),
        encoding,
        content_length
    )
}

pub(super) fn response_read_error(
    label: &str,
    error: reqwest::Error,
    timeout_secs: u64,
    meta: &str,
) -> AppError {
    if error.is_timeout() {
        return AppError::Timeout(format!(
            "{label}响应读取超时（读取空闲超时配置为 {timeout_secs} 秒）；{meta}；底层错误：{}",
            error_chain(&error)
        ));
    }
    if error.is_decode() {
        return internal_error(format!(
            "{label}响应体解码失败: {error}; {meta}; 如果失败耗时接近 {timeout_secs} 秒，通常是模型生成过慢、服务端提前断开或压缩响应不完整"
        ));
    }

    internal_error(format!("{label}响应读取失败: {error}; {meta}"))
}

pub(super) async fn response_text(
    resp: reqwest::Response,
    label: &str,
    timeout_secs: u64,
) -> Result<String, AppError> {
    let meta = response_meta(&resp);
    resp.text()
        .await
        .map_err(|e| response_read_error(label, e, timeout_secs, &meta))
}

pub(super) fn response_preview(body: &str, max_chars: usize) -> String {
    let mut preview = body.chars().take(max_chars).collect::<String>();
    if body.chars().count() > max_chars {
        preview.push('…');
    }
    preview
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;
    use std::time::Instant;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn early_body_timeout_does_not_claim_the_configured_deadline_elapsed() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            socket.read(&mut request).await.unwrap();
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 100000\r\n\r\ndata: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"partial\"},\"finish_reason\":null}]}\n\n").await.unwrap();
            std::future::pending::<()>().await;
        });
        let response = Client::builder()
            .no_proxy()
            .read_timeout(Duration::from_millis(200))
            .build()
            .unwrap()
            .get(url)
            .send()
            .await
            .unwrap();
        let stream = crate::stream::chat_chunk_stream(
            response.bytes_stream(),
            300,
            "timeout-fixture".into(),
            Instant::now() - Duration::from_secs(39),
        );
        futures::pin_mut!(stream);
        assert_eq!(
            stream.next().await.unwrap().unwrap().content.as_deref(),
            Some("partial")
        );
        let error = stream.next().await.unwrap().unwrap_err();
        server.abort();
        assert!(server.await.unwrap_err().is_cancelled());
        assert!(matches!(error, AppError::Timeout(_)));
        let message = error.to_string();
        assert!(message.contains("elapsed=39."), "{message}");
        assert!(message.contains("data_idle="));
        assert!(message.contains("parsed_chunks=1"));
        assert!(message.contains("配置为 300 秒"));
        assert!(!message.contains("在 300 秒内没有收到新数据"));
        assert!(stream.next().await.is_none());
    }

    #[test]
    fn http_transport_profiles_are_bounded_and_unique() {
        for timeout in 10_000..10_000 + HTTP_CLIENT_PROFILE_LIMIT as u64 + 3 {
            build_http_client(timeout, 10);
        }
        let clients = HTTP_CLIENTS.lock().unwrap();
        assert!(clients.len() <= HTTP_CLIENT_PROFILE_LIMIT);
        let profiles = clients
            .iter()
            .map(|(profile, _)| *profile)
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(profiles.len(), clients.len());
    }
}
