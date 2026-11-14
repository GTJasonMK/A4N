use async_trait::async_trait;
use base64::Engine as _;
use serde_json::{Value, json};

use a4n_domain::ProviderError as AppError;
use a4n_video_provider_contract::{
    ARK_VIDEO_BACKEND, DASHSCOPE_VIDEO_BACKEND, VERTEX_VEO_VIDEO_BACKEND, VideoGenerationResult,
    VideoJobState, VideoJobStatus, VideoProvider, validate_video_provider_duration,
    video_provider_prompt,
};
use a4n_video_sidecar_contract::{VideoGenerationRequest, VideoMediaInput};

use crate::download::{download_video_url, download_video_url_with_bearer};
use crate::format::detect_video_format_from_bytes;
use crate::gemini_veo::GeminiVeoVideoProvider;
use crate::transport::{self, ApiKeyAuth};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy)]
pub(crate) enum NativeVideoProtocol {
    Ark,
    Dashscope,
    Vertex,
}

pub(crate) struct NativeVideoProvider {
    protocol: NativeVideoProtocol,
    base_url: String,
    api_key: String,
    client: a4n_provider_http::ProviderHttpClient,
}

impl NativeVideoProvider {
    pub(crate) fn new(
        protocol: NativeVideoProtocol,
        base_url: &str,
        api_key: &str,
        client: a4n_provider_http::ProviderHttpClient,
    ) -> Result<Self, AppError> {
        let base_url = base_url.trim().trim_end_matches('/');
        if base_url.is_empty() {
            return Err(AppError::Configuration("视频配置缺少 API Base URL".into()));
        }
        if api_key.trim().is_empty() {
            return Err(AppError::Configuration(
                "视频配置缺少 API Key 或 Access Token".into(),
            ));
        }
        Ok(Self {
            protocol,
            base_url: base_url.to_string(),
            api_key: api_key.trim().to_string(),
            client,
        })
    }

    fn submit_url(&self, model: &str) -> Result<String, AppError> {
        let model = non_empty(model, "model")?;
        Ok(match self.protocol {
            NativeVideoProtocol::Ark => format!("{}/contents/generations/tasks", self.base_url),
            NativeVideoProtocol::Dashscope => format!(
                "{}/services/aigc/video-generation/video-synthesis",
                self.base_url
            ),
            NativeVideoProtocol::Vertex => {
                validate_path_segment(model)?;
                format!("{}:predictLongRunning", self.vertex_model_url(model))
            }
        })
    }

    fn task_url(&self, job_id: &str) -> Result<String, AppError> {
        let job_id = non_empty(job_id, "job_id")?;
        Ok(match self.protocol {
            NativeVideoProtocol::Ark => {
                validate_path_segment(job_id)?;
                format!("{}/contents/generations/tasks/{job_id}", self.base_url)
            }
            NativeVideoProtocol::Dashscope => {
                validate_path_segment(job_id)?;
                format!("{}/tasks/{job_id}", self.base_url)
            }
            NativeVideoProtocol::Vertex => {
                let model = job_id
                    .split_once("/models/")
                    .and_then(|(_, value)| value.split_once("/operations/"))
                    .ok_or_else(|| {
                        AppError::InvalidArgument("Vertex operation name 格式无效".into())
                    })?;
                validate_path_segment(model.0)?;
                validate_path_segment(model.1)?;
                format!("{}:fetchPredictOperation", self.vertex_model_url(model.0))
            }
        })
    }

    fn vertex_model_url(&self, model: &str) -> String {
        if self.base_url.ends_with("/models") {
            format!("{}/{}", self.base_url, model)
        } else {
            format!("{}/models/{}", self.base_url, model)
        }
    }

    fn request_body(&self, req: &VideoGenerationRequest) -> Result<Value, AppError> {
        req.validate_dimensions()
            .map_err(AppError::InvalidArgument)?;
        match self.protocol {
            NativeVideoProtocol::Ark => ark_request_body(req),
            NativeVideoProtocol::Dashscope => dashscope_request_body(req),
            NativeVideoProtocol::Vertex => {
                GeminiVeoVideoProvider::request_body_with_image_mapper(req, vertex_image_data)
            }
        }
    }

    pub(crate) fn request_body_preview(
        protocol: NativeVideoProtocol,
        req: &VideoGenerationRequest,
    ) -> Result<Value, AppError> {
        match protocol {
            NativeVideoProtocol::Ark => ark_request_body(req),
            NativeVideoProtocol::Dashscope => dashscope_request_body(req),
            NativeVideoProtocol::Vertex => GeminiVeoVideoProvider::request_body_with_image_mapper(
                req,
                vertex_image_data_preview,
            ),
        }
    }

    async fn fetch(&self, job_id: &str) -> Result<Value, AppError> {
        match self.protocol {
            NativeVideoProtocol::Vertex => {
                let url = self.task_url(job_id)?;
                transport::post_json(
                    &self.client,
                    &self.api_key,
                    ApiKeyAuth::TrimmedBearer,
                    &url,
                    &json!({"operationName": job_id}),
                    None,
                    "Vertex Veo 任务查询",
                )
                .await
            }
            _ => {
                transport::get_json(
                    &self.client,
                    &self.api_key,
                    ApiKeyAuth::TrimmedBearer,
                    &self.task_url(job_id)?,
                    self.protocol.task_label(),
                )
                .await
            }
        }
    }

    async fn fetch_status(&self, job_id: &str) -> Result<Option<Value>, AppError> {
        match self.protocol {
            NativeVideoProtocol::Vertex => {
                let url = self.task_url(job_id)?;
                transport::post_status_json(
                    &self.client,
                    &self.api_key,
                    ApiKeyAuth::TrimmedBearer,
                    &url,
                    &json!({"operationName": job_id}),
                    "Vertex Veo 任务状态查询",
                )
                .await
            }
            _ => {
                transport::get_status_json(
                    &self.client,
                    &self.api_key,
                    ApiKeyAuth::TrimmedBearer,
                    &self.task_url(job_id)?,
                    self.protocol.task_label(),
                )
                .await
            }
        }
    }

    async fn completed_result(
        &self,
        value: &Value,
        job_id: Option<String>,
    ) -> Result<VideoGenerationResult, AppError> {
        let (bytes, format) = match self.protocol {
            NativeVideoProtocol::Ark => {
                let url = value
                    .pointer("/content/video_url")
                    .and_then(Value::as_str)
                    .filter(|url| !url.trim().is_empty())
                    .ok_or_else(|| {
                        AppError::Internal("方舟任务已完成但缺少 content.video_url".into())
                    })?;
                download_video_url(&self.client, url, None).await?
            }
            NativeVideoProtocol::Dashscope => {
                let url = value
                    .pointer("/output/video_url")
                    .or_else(|| value.pointer("/results/0/video_url"))
                    .and_then(Value::as_str)
                    .filter(|url| !url.trim().is_empty())
                    .ok_or_else(|| AppError::Internal("Wan 任务已完成但缺少视频 URL".into()))?;
                download_video_url(&self.client, url, None).await?
            }
            NativeVideoProtocol::Vertex => {
                decode_vertex_video(&self.client, &self.api_key, value).await?
            }
        };
        let mut metadata = value.clone();
        for pointer in ["/response/videos/0", "/response/generatedVideos/0/video"] {
            if let Some(video) = metadata.pointer_mut(pointer).and_then(Value::as_object_mut) {
                video.remove("bytesBase64Encoded");
            }
        }
        Ok(VideoGenerationResult {
            bytes,
            format,
            provider_job_id: job_id,
            metadata,
        })
    }
}

impl NativeVideoProtocol {
    fn task_label(self) -> &'static str {
        match self {
            Self::Ark => "火山方舟视频任务查询",
            Self::Dashscope => "Wan 视频任务查询",
            Self::Vertex => "Vertex Veo 任务查询",
        }
    }
}

#[async_trait]
impl VideoProvider for NativeVideoProvider {
    async fn generate(
        &self,
        req: VideoGenerationRequest,
        provider_idempotency_key_sha256: Option<&str>,
    ) -> Result<VideoGenerationResult, AppError> {
        let body = self.request_body(&req)?;
        validate_video_provider_duration(self.protocol.backend_id(), req.duration_secs)
            .map_err(AppError::InvalidArgument)?;
        let url = self.submit_url(&req.model)?;
        let headers: &[(&str, &str)] = match self.protocol {
            NativeVideoProtocol::Dashscope => [("X-DashScope-Async", "enable")].as_slice(),
            _ => &[][..],
        };
        let value = transport::post_json_with_headers(
            &self.client,
            &self.api_key,
            ApiKeyAuth::TrimmedBearer,
            &url,
            &body,
            provider_idempotency_key_sha256,
            self.protocol.submit_label(),
            headers,
        )
        .await?;
        if let Some(status) = self.protocol.status(&value) {
            match status {
                JobStatus::Failed(message) => return Err(AppError::Internal(message)),
                JobStatus::Cancelled => {
                    return Err(AppError::Internal("视频任务已取消".into()));
                }
                JobStatus::Completed => {
                    return self
                        .completed_result(&value, self.protocol.job_id(&value))
                        .await;
                }
                JobStatus::Pending | JobStatus::Running => {}
            }
        } else {
            return Err(AppError::Internal("原生视频生成响应缺少可识别状态".into()));
        }
        let job_id = self
            .protocol
            .job_id(&value)
            .ok_or_else(|| AppError::Internal("原生视频生成响应缺少任务 ID".into()))?;
        Ok(VideoGenerationResult {
            bytes: Vec::new(),
            format: String::new(),
            provider_job_id: Some(job_id),
            metadata: value,
        })
    }

    async fn poll(&self, job_id: &str) -> Result<VideoJobState, AppError> {
        let value = self.fetch(job_id).await?;
        match self.protocol.status(&value) {
            Some(JobStatus::Pending) => Ok(VideoJobState::Pending),
            Some(JobStatus::Running) => Ok(VideoJobState::Running),
            Some(JobStatus::Completed) => self
                .completed_result(&value, Some(job_id.to_string()))
                .await
                .map(VideoJobState::Completed),
            Some(JobStatus::Failed(message)) => Ok(VideoJobState::Failed(message)),
            Some(JobStatus::Cancelled) => Ok(VideoJobState::Failed("视频任务已取消".into())),
            None => Err(AppError::Internal("原生视频任务响应缺少可识别状态".into())),
        }
    }

    async fn status(&self, job_id: &str) -> Result<VideoJobStatus, AppError> {
        let Some(value) = self.fetch_status(job_id).await? else {
            return Ok(VideoJobStatus::NotFound);
        };
        Ok(match self.protocol.status(&value) {
            Some(JobStatus::Pending) => VideoJobStatus::Pending,
            Some(JobStatus::Running) => VideoJobStatus::Running,
            Some(JobStatus::Completed) => VideoJobStatus::Completed,
            Some(JobStatus::Failed(message)) => VideoJobStatus::Failed(message),
            Some(JobStatus::Cancelled) => VideoJobStatus::Cancelled,
            None => return Err(AppError::Internal("原生视频任务响应缺少可识别状态".into())),
        })
    }
}

#[derive(Debug)]
enum JobStatus {
    Pending,
    Running,
    Completed,
    Failed(String),
    Cancelled,
}

impl NativeVideoProtocol {
    fn backend_id(self) -> &'static str {
        match self {
            Self::Ark => ARK_VIDEO_BACKEND,
            Self::Dashscope => DASHSCOPE_VIDEO_BACKEND,
            Self::Vertex => VERTEX_VEO_VIDEO_BACKEND,
        }
    }

    fn submit_label(self) -> &'static str {
        match self {
            Self::Ark => "火山方舟视频生成",
            Self::Dashscope => "Wan 视频生成",
            Self::Vertex => "Vertex Veo 视频生成",
        }
    }

    fn job_id(self, value: &Value) -> Option<String> {
        match self {
            Self::Ark => text_at(value, &["id"]),
            Self::Dashscope => {
                text_at(value, &["output", "task_id"]).or_else(|| text_at(value, &["task_id"]))
            }
            Self::Vertex => text_at(value, &["name"]),
        }
        .map(str::to_string)
    }

    fn status(self, value: &Value) -> Option<JobStatus> {
        if matches!(self, Self::Vertex) {
            if let Some(error) = value.get("error").filter(|error| !error.is_null()) {
                return Some(JobStatus::Failed(error_message(error)));
            }
            return match value.get("done") {
                Some(Value::Bool(false)) => Some(JobStatus::Running),
                Some(Value::Bool(true)) => Some(JobStatus::Completed),
                None if text_at(value, &["name"]).is_some() => Some(JobStatus::Running),
                _ => None,
            };
        }
        let raw = match self {
            Self::Ark => text_at(value, &["status"]),
            Self::Dashscope => {
                text_at(value, &["output", "task_status"]).or_else(|| text_at(value, &["status"]))
            }
            Self::Vertex => unreachable!(),
        }?;
        let raw = raw.to_ascii_lowercase();
        Some(match raw.as_str() {
            "queued" | "pending" | "submitted" => JobStatus::Pending,
            "running" | "processing" | "in_progress" => JobStatus::Running,
            "succeeded" | "success" | "completed" | "done" => JobStatus::Completed,
            "cancelled" | "canceled" => JobStatus::Cancelled,
            "failed" | "error" | "expired" => JobStatus::Failed(error_message(value)),
            _ => return None,
        })
    }
}

fn ark_request_body(req: &VideoGenerationRequest) -> Result<Value, AppError> {
    let mut content = vec![json!({
        "type": "text",
        "text": video_provider_prompt(ARK_VIDEO_BACKEND, &req.prompt, req.negative_prompt.as_deref())
            .map_err(AppError::InvalidArgument)?,
    })];
    match &req.media {
        VideoMediaInput::None => {}
        VideoMediaInput::Frames {
            first,
            last,
            references,
        } => {
            content.push(ark_media("image_url", first, Some("first_frame")));
            if let Some(last) = last {
                content.push(ark_media("image_url", last, Some("last_frame")));
            }
            content.extend(
                references
                    .iter()
                    .map(|value| ark_media("image_url", value, Some("reference_image"))),
            );
        }
        VideoMediaInput::References {
            images,
            videos,
            audio,
        } => {
            content.extend(
                images
                    .iter()
                    .map(|value| ark_media("image_url", value, Some("reference_image"))),
            );
            content.extend(
                videos
                    .iter()
                    .map(|value| ark_media("video_url", value, Some("reference_video"))),
            );
            content.extend(
                audio
                    .iter()
                    .map(|value| ark_media("audio_url", value, Some("reference_audio"))),
            );
        }
    }
    let mut body = json!({
        "model": req.model,
        "content": content,
        "resolution": ark_resolution(req.width, req.height),
        "ratio": if req.media.first_frame().is_some() { "adaptive" } else { ratio(req.width, req.height) },
        "duration": req.duration_secs,
        "watermark": false,
    });
    if !req.model.starts_with("doubao-seedance-1-") {
        body["generate_audio"] = json!(true);
    }
    Ok(body)
}

fn ark_media(kind: &str, value: &str, role: Option<&str>) -> Value {
    let mut item = json!({"type": kind});
    item[kind] = json!({"url": value});
    if let Some(role) = role {
        item["role"] = json!(role);
    }
    item
}

fn dashscope_request_body(req: &VideoGenerationRequest) -> Result<Value, AppError> {
    let mut input = json!({"prompt": req.prompt});
    if let Some(negative) = req
        .negative_prompt
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        input["negative_prompt"] = json!(negative);
    }
    let mut parameters = json!({
        "resolution": dashscope_resolution(req.width, req.height),
        "duration": req.duration_secs,
        "prompt_extend": true,
        "watermark": false,
    });
    if let Some(first) = req.media.first_frame() {
        let mut media = vec![json!({"type":"first_frame","url":first})];
        if let Some(last) = req.media.last_frame() {
            media.push(json!({"type":"last_frame","url":last}));
        }
        input["media"] = json!(media);
    } else {
        parameters["ratio"] = json!(ratio(req.width, req.height));
    }
    Ok(json!({
        "model": req.model,
        "input": input,
        "parameters": parameters,
    }))
}

fn vertex_image_data(raw: &str, label: &str) -> Result<Value, AppError> {
    let raw = raw.trim();
    let Some(rest) = raw.strip_prefix("data:") else {
        return Err(AppError::InvalidArgument(format!(
            "Vertex Veo {label} 必须是 data URL"
        )));
    };
    let Some((metadata, payload)) = rest.split_once(',') else {
        return Err(AppError::InvalidArgument(format!(
            "Vertex Veo {label} data URL 无效"
        )));
    };
    let mime = metadata.split(';').next().unwrap_or_default().trim();
    if !mime.starts_with("image/")
        || !metadata
            .split(';')
            .skip(1)
            .any(|part| part.eq_ignore_ascii_case("base64"))
    {
        return Err(AppError::InvalidArgument(format!(
            "Vertex Veo {label} 必须是 base64 image data URL"
        )));
    }
    let payload = payload.trim();
    base64::engine::general_purpose::STANDARD
        .decode(payload)
        .map_err(|error| {
            AppError::InvalidArgument(format!("Vertex Veo {label} base64 无效：{error}"))
        })?;
    Ok(json!({"bytesBase64Encoded": payload, "mimeType": mime}))
}

fn vertex_image_data_preview(raw: &str, label: &str) -> Result<Value, AppError> {
    let raw = raw.trim();
    if let Some(rest) = raw.strip_prefix("data:") {
        if let Some((metadata, payload)) = rest.split_once(',') {
            let mime = metadata.split(';').next().unwrap_or_default().trim();
            if mime.starts_with("image/") {
                return Ok(json!({
                    "bytesBase64Encoded": format!("[已省略内联媒体数据: label={label}, payload_chars={}]", payload.trim().chars().count()),
                    "mimeType": mime,
                }));
            }
        }
    }
    Ok(json!({
        "bytesBase64Encoded": format!("[预览媒体占位: label={label}, source={}]", raw.chars().take(160).collect::<String>()),
        "mimeType": "image/png",
    }))
}

async fn decode_vertex_video(
    client: &a4n_provider_http::ProviderHttpClient,
    api_key: &str,
    value: &Value,
) -> Result<(Vec<u8>, String), AppError> {
    for pointer in [
        "/response/generatedVideos/0/video/bytesBase64Encoded",
        "/response/videos/0/bytesBase64Encoded",
        "/response/generatedVideos/0/video/uri",
        "/response/videos/0/gcsUri",
    ] {
        if let Some(raw) = value
            .pointer(pointer)
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
        {
            if pointer.ends_with("Encoded") {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(raw)
                    .map_err(|error| {
                        AppError::Internal(format!("Vertex Veo 视频 base64 解码失败：{error}"))
                    })?;
                let format = detect_video_format_from_bytes(&bytes)?;
                return Ok((bytes, format));
            }
            return download_video_url_with_bearer(client, raw, None, api_key).await;
        }
    }
    Err(AppError::Internal(
        "Vertex Veo 任务已完成但缺少视频产物".into(),
    ))
}

fn ratio(width: i32, height: i32) -> &'static str {
    let ratio = width as f32 / height as f32;
    if (ratio - 16.0 / 9.0).abs() < 0.05 {
        "16:9"
    } else if (ratio - 9.0 / 16.0).abs() < 0.05 {
        "9:16"
    } else if (ratio - 4.0 / 3.0).abs() < 0.05 {
        "4:3"
    } else if (ratio - 3.0 / 4.0).abs() < 0.05 {
        "3:4"
    } else {
        "1:1"
    }
}

fn ark_resolution(width: i32, height: i32) -> &'static str {
    if width.max(height) >= 1800 {
        "1080p"
    } else if width.max(height) >= 900 {
        "720p"
    } else {
        "480p"
    }
}

fn dashscope_resolution(width: i32, height: i32) -> &'static str {
    if width.min(height) >= 1000 {
        "1080P"
    } else {
        "720P"
    }
}

fn text_at<'a>(value: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut current = value;
    for key in path {
        current = current.get(*key)?;
    }
    current.as_str().map(str::trim).filter(|v| !v.is_empty())
}

fn error_message(value: &Value) -> String {
    let value = value
        .get("error")
        .or_else(|| value.get("output"))
        .unwrap_or(value);
    value
        .get("message")
        .and_then(Value::as_str)
        .or_else(|| value.get("code").and_then(Value::as_str))
        .unwrap_or("原生视频任务失败")
        .to_string()
}

fn validate_path_segment(value: &str) -> Result<(), AppError> {
    if value.is_empty()
        || matches!(value, "." | "..")
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err(AppError::InvalidArgument(
            "视频模型或任务路径标识无效".into(),
        ));
    }
    Ok(())
}

fn non_empty<'a>(value: &'a str, field: &str) -> Result<&'a str, AppError> {
    let value = value.trim();
    if value.is_empty() {
        Err(AppError::InvalidArgument(format!("视频 {field} 不能为空")))
    } else {
        Ok(value)
    }
}
