use serde_json::Value;
use std::{error::Error, time::Instant};

use a4n_domain::ProviderError as AppError;

use crate::idempotency::with_provider_idempotency_key;
use crate::response::{parse_json_response, parse_json_response_allow_not_found};

/// Provider-specific key handling is intentionally explicit: some legacy
/// endpoints receive the raw value, while others require trimming or a
/// non-Bearer header.
#[derive(Clone, Copy)]
pub(crate) enum ApiKeyAuth {
    Bearer,
    TrimmedBearer,
    TrimmedHeader(&'static str),
}

pub(crate) fn apply_api_key(
    request: reqwest::RequestBuilder,
    api_key: &str,
    auth: ApiKeyAuth,
) -> reqwest::RequestBuilder {
    match auth {
        ApiKeyAuth::Bearer if !api_key.is_empty() => request.bearer_auth(api_key),
        ApiKeyAuth::TrimmedBearer if !api_key.trim().is_empty() => {
            request.bearer_auth(api_key.trim())
        }
        ApiKeyAuth::TrimmedHeader(name) if !api_key.trim().is_empty() => {
            request.header(name, api_key.trim())
        }
        _ => request,
    }
}

pub(crate) async fn post_json(
    client: &a4n_provider_http::ProviderHttpClient,
    api_key: &str,
    auth: ApiKeyAuth,
    url: &str,
    body: &Value,
    provider_idempotency_key_sha256: Option<&str>,
    label: &str,
) -> Result<Value, AppError> {
    post_json_with_headers(
        client,
        api_key,
        auth,
        url,
        body,
        provider_idempotency_key_sha256,
        label,
        &[],
    )
    .await
}

pub(crate) async fn post_json_with_headers(
    client: &a4n_provider_http::ProviderHttpClient,
    api_key: &str,
    auth: ApiKeyAuth,
    url: &str,
    body: &Value,
    provider_idempotency_key_sha256: Option<&str>,
    label: &str,
    headers: &[(&str, &str)],
) -> Result<Value, AppError> {
    let body = serde_json::to_vec(body)
        .map_err(|error| AppError::Internal(format!("{label}请求体序列化失败：{error}")))?;
    let request_body_bytes = body.len();
    tracing::debug!(
        request_body_bytes,
        provider_label = label,
        "视频 provider 请求体已准备"
    );
    let mut request = apply_api_key(
        client
            .post(url)?
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body),
        api_key,
        auth,
    );
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = with_provider_idempotency_key(request, provider_idempotency_key_sha256)?;
    let response = send(request, label).await.map_err(|error| match error {
        AppError::Internal(message) => AppError::Internal(format!(
            "{message}；实际 JSON 请求体 {request_body_bytes} 字节"
        )),
        AppError::Timeout(message) => AppError::Timeout(format!(
            "{message}；实际 JSON 请求体 {request_body_bytes} 字节"
        )),
        error => error,
    })?;
    parse_json_response(response, label)
        .await
        .map_err(|error| append_request_body_size(error, request_body_bytes))
}

fn append_request_body_size(error: AppError, request_body_bytes: usize) -> AppError {
    match error {
        AppError::InvalidArgument(message) if message.contains("413 Payload Too Large") => {
            AppError::InvalidArgument(format!(
                "{message}；实际 JSON 请求体约 {request_body_bytes} 字节"
            ))
        }
        error => error,
    }
}

pub(crate) async fn get_json(
    client: &a4n_provider_http::ProviderHttpClient,
    api_key: &str,
    auth: ApiKeyAuth,
    url: &str,
    label: &str,
) -> Result<Value, AppError> {
    let response = send(apply_api_key(client.get(url)?, api_key, auth), label).await?;
    parse_json_response(response, label).await
}

pub(crate) async fn get_status_json(
    client: &a4n_provider_http::ProviderHttpClient,
    api_key: &str,
    auth: ApiKeyAuth,
    url: &str,
    label: &str,
) -> Result<Option<Value>, AppError> {
    let response = send(apply_api_key(client.get(url)?, api_key, auth), label).await?;
    parse_json_response_allow_not_found(response, label).await
}

pub(crate) async fn post_status_json(
    client: &a4n_provider_http::ProviderHttpClient,
    api_key: &str,
    auth: ApiKeyAuth,
    url: &str,
    body: &Value,
    label: &str,
) -> Result<Option<Value>, AppError> {
    let body = serde_json::to_vec(body)
        .map_err(|error| AppError::Internal(format!("{label}请求体序列化失败：{error}")))?;
    let request = apply_api_key(
        client
            .post(url)?
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body),
        api_key,
        auth,
    );
    let response = send(request, label).await?;
    parse_json_response_allow_not_found(response, label).await
}

async fn send(
    request: reqwest::RequestBuilder,
    label: &str,
) -> Result<reqwest::Response, AppError> {
    let started = Instant::now();
    request.send().await.map_err(|error| {
        let timeout = error.is_timeout();
        let kind = match (timeout, error.is_connect()) {
            (true, true) => "连接超时",
            (true, false) => "等待响应超时",
            (false, true) => "连接失败",
            (false, false) => "发送失败",
        };
        let error = error.without_url();
        let mut details = vec![error.to_string()];
        let mut cause = error.source();
        while let Some(error) = cause {
            details.push(error.to_string());
            cause = error.source();
        }
        let message = format!(
            "{label}请求{kind}（耗时 {:.1} 秒）：{}",
            started.elapsed().as_secs_f64(),
            details.join("；原因：")
        );
        if timeout {
            AppError::Timeout(message)
        } else {
            AppError::Internal(message)
        }
    })
}

#[cfg(test)]
mod tests {
    use reqwest::header::AUTHORIZATION;

    use super::*;

    #[tokio::test]
    async fn connection_failure_keeps_cause_and_size_without_url_or_credentials() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        let identity = a4n_test_support::provider_http::provider_identity("seedance2-video", &base);
        let client =
            a4n_provider_http::ProviderHttpClient::new(&identity, &base, 1, 1, false).unwrap();
        let error = post_json(
            &client,
            "private-key",
            ApiKeyAuth::TrimmedBearer,
            &format!("{base}/videos?token=private-token"),
            &serde_json::json!({"model":"wan3.0-video"}),
            None,
            "Seedance",
        )
        .await
        .unwrap_err();
        let message = error.to_string();
        assert!(message.contains("连接失败"));
        assert!(message.contains("原因："));
        assert!(message.contains("实际 JSON 请求体"));
        for secret in [&base, "private-key", "private-token"] {
            assert!(!message.contains(secret));
        }
    }

    #[tokio::test]
    async fn response_timeout_is_reported_as_timeout() {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = [0; 4096];
            socket.read(&mut buffer).await.unwrap();
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        });
        let identity = a4n_test_support::provider_http::provider_identity("seedance2-video", &base);
        let client =
            a4n_provider_http::ProviderHttpClient::new(&identity, &base, 1, 1, false).unwrap();
        let result = post_json(
            &client,
            "key",
            ApiKeyAuth::Bearer,
            &base,
            &serde_json::json!({"model":"wan3.0-video"}),
            None,
            "Seedance",
        )
        .await;
        server.abort();
        assert!(
            matches!(result, Err(AppError::Timeout(message)) if message.contains("等待响应超时") && message.contains("实际 JSON 请求体"))
        );
    }

    #[test]
    fn preserves_each_api_key_auth_policy() {
        let raw = apply_api_key(
            reqwest::Client::new().get("https://example.test"),
            "raw-key",
            ApiKeyAuth::Bearer,
        )
        .build()
        .unwrap();
        assert_eq!(raw.headers()[AUTHORIZATION], "Bearer raw-key");

        let trimmed = apply_api_key(
            reqwest::Client::new().get("https://example.test"),
            "  trimmed-key  ",
            ApiKeyAuth::TrimmedBearer,
        )
        .build()
        .unwrap();
        assert_eq!(trimmed.headers()[AUTHORIZATION], "Bearer trimmed-key");

        let google = apply_api_key(
            reqwest::Client::new().get("https://example.test"),
            "  google-key  ",
            ApiKeyAuth::TrimmedHeader("x-goog-api-key"),
        )
        .build()
        .unwrap();
        assert_eq!(google.headers()["x-goog-api-key"], "google-key");
    }

    #[test]
    fn payload_too_large_error_reports_serialized_request_size() {
        let error = append_request_body_size(
            AppError::InvalidArgument("请求返回 413 Payload Too Large".to_string()),
            4_096,
        );
        assert!(error.to_string().contains("4096"));
    }
}
