//! Runtime-facing contracts for Canvas node execution and request previews.

use a4n_api_contract::canvas::CanvasRunSummary;
use a4n_canvas_contract::{
    CanvasImageNodeApplicationInput, CanvasNodeWorkerPort, CanvasPreviewNodeApplicationInput,
    CanvasTextNodeApplicationInput, CanvasVideoNodeApplicationInput,
};
use a4n_error::AppError;
use a4n_image_host_contract::{ImageGenerationHostPort, ImageGenerationProgress};
use a4n_llm_provider_contract::provider::{ChatRequest, ChatResponse};
use a4n_media_contract::VideoProbeProperties;
use a4n_provider_contract::VideoProviderConfig;
use a4n_video_host_contract::{CanvasVideoPreviewHostPort, VideoProviderPollingPort};
use a4n_video_provider_contract::VideoGenerationResult;
use async_trait::async_trait;
use serde_json::Value;

#[derive(Debug, Clone)]
pub enum CanvasNodeRequestPreview {
    Image(a4n_canvas_contract::GenerateCanvasImageInput),
    Video(a4n_canvas_contract::GenerateCanvasVideoInput),
    Llm(ChatRequest),
}

#[derive(Debug)]
pub struct CanvasTextGenerationLlmCall {
    pub project_id: i64,
    pub workflow_run_id: i64,
    pub config_id: Option<i64>,
    pub request: ChatRequest,
}

#[async_trait]
pub trait CanvasTextGenerationLlmPort: Send + Sync {
    async fn max_output_tokens(&self, config_id: Option<i64>) -> Result<usize, AppError>;
    async fn stream_complete(
        &self,
        input: CanvasTextGenerationLlmCall,
    ) -> Result<ChatResponse, AppError>;
}

#[async_trait]
pub trait CanvasPreviewApplicationPort: Send + Sync {
    async fn prepare_node(
        &self,
        input: CanvasPreviewNodeApplicationInput,
        worker: &dyn CanvasNodeWorkerPort,
    ) -> Result<CanvasNodeRequestPreview, AppError>;
}

#[async_trait]
pub trait CanvasTextNodeApplicationPort: Send + Sync {
    async fn run_text(
        &self,
        input: CanvasTextNodeApplicationInput,
        worker: &dyn CanvasNodeWorkerPort,
        llm_port: Option<&dyn CanvasTextGenerationLlmPort>,
    ) -> Result<CanvasRunSummary, AppError>;
}

#[async_trait]
pub trait CanvasImageNodeApplicationPort: Send + Sync {
    async fn run_image(
        &self,
        input: CanvasImageNodeApplicationInput,
        worker: &dyn CanvasNodeWorkerPort,
        host_port: &dyn ImageGenerationHostPort,
        progress: &ImageGenerationProgress<'_>,
    ) -> Result<CanvasRunSummary, AppError>;
}

#[derive(Debug, Clone)]
pub struct CanvasVideoProviderInput {
    pub user_id: i64,
    pub project_id: i64,
    pub workflow_run_id: i64,
    pub config: VideoProviderConfig,
    pub request: a4n_video_sidecar_contract::VideoGenerationInput,
}

pub struct PreparedCanvasVideoFile {
    pub staging_path: String,
    pub final_path: String,
}

#[async_trait]
pub trait CanvasVideoGenerationHostPort:
    CanvasVideoPreviewHostPort + VideoProviderPollingPort
{
    async fn submit_canvas_video(
        &self,
        input: CanvasVideoProviderInput,
    ) -> Result<VideoGenerationResult, AppError>;

    fn prepare_canvas_video_file(
        &self,
        project_id: i64,
        video_id: i64,
        format: &str,
    ) -> Result<PreparedCanvasVideoFile, AppError>;

    fn write_canvas_video_file(&self, staging_path: &str, bytes: &[u8]) -> Result<(), AppError>;

    async fn probe_canvas_video_file(
        &self,
        staging_path: &str,
    ) -> Result<VideoProbeProperties, AppError>;

    fn runtime_config_snapshot(&self) -> Option<Value>;
}

#[async_trait]
pub trait CanvasVideoNodeApplicationPort: Send + Sync {
    async fn run_video(
        &self,
        input: CanvasVideoNodeApplicationInput,
        worker: &dyn CanvasNodeWorkerPort,
        host_port: &dyn CanvasVideoGenerationHostPort,
    ) -> Result<CanvasRunSummary, AppError>;
}
